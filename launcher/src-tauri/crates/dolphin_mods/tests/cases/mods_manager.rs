//! The manager with stand-ins for the settings, the Dolphin manager, the disc checks
//! (`disc_identity`, `read_disc_info`), the accounts server's stores and the room lookup. Each
//! group of cases is a module.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::{BoxFuture, FutureExt};
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_dolphin_base::brawl_disc::BRAWL_NTSC_U_DISC;
use ppo_dolphin_games::types::InstalledGame;
use ppo_dolphin_mods::build_hash::{build_hash_key, BuildPaths, BUILD_HASH_VERSION};
use ppo_dolphin_mods::build_hash_text::combine_build_hash;
use ppo_dolphin_mods::code_keys::{code_key, RoomCode};
use ppo_dolphin_mods::disc_info::DiscInfo;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::mods_args::{ModsOfflineSaves, ModsRoomArg};
use ppo_dolphin_mods::mods_manager::*;
use ppo_dolphin_mods::room_match::match_room;
use ppo_dolphin_mods::room_save::{unpack_room_save, RoomSaveStore, COLLECT_VFF};
use ppo_dolphin_mods::save_import::{save_store_dir, title_data_dir};
use ppo_dolphin_mods::sd_hash::SdHashFn;
use ppo_dolphin_mods::sd_listing::SdListingStore;
use ppo_dolphin_mods::types::*;
use ppo_dolphin_mods::types::{DiscPlatform, ModCodeKind};
use serde_json::{json, Map, Value};

use crate::common::TempDir;

const OLD_DISC: &str = "0e95949ac585f357e79fcd34b20670b5dca97ac2";
/// `expect.any(String)` in an expected object of `assert_match`.
const ANY_STRING: &str = "\u{0}any string";

// ---------------------------------------------------------------------------------------------
// The stand-ins (`tmp`, `netplayRunning`, the two disc_info stand-ins) are one rig per test.

struct Rig {
    tmp: TempDir,
    netplay_running: Arc<AtomicBool>,
    disc_calls: Arc<AtomicUsize>,
    disc_once: Arc<Mutex<VecDeque<String>>>,
    read_calls: Arc<AtomicUsize>,
}

/// The settings: a plain object (`get` answers it, `updateSetting` sets a key).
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

type Launches = Arc<Mutex<Vec<Value>>>;
type Offline = Arc<Mutex<Vec<(Value, Option<ModsOfflineSaves>)>>>;
type Closers = Arc<Mutex<Vec<OnClose>>>;

/// The Dolphin manager: four methods; the others throw as calling a method the stand-in lacks does.
struct Dolphin {
    user: String,
    running: Arc<AtomicBool>,
    launches: Launches,
    offline: Offline,
    closers: Closers,
}

fn not_a_function(name: &str) -> ModsError {
    ModsError::named("TypeError", format!("this.dolphin.{name} is not a function"))
}

impl ModsDolphin for Dolphin {
    fn netplay_user_folder(&self) -> String {
        self.user.clone()
    }
    fn netplay_online_dir(&self) -> String {
        node_path::join(&[&self.user, "Online"])
    }
    fn is_netplay_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
    fn close_netplay_for_other_game(&self) -> BoxFuture<'static, ModsResult<bool>> {
        async { Err(not_a_function("closeNetplayForOtherGame")) }.boxed()
    }
    fn netplay_open_message(&self) -> String {
        String::new()
    }
    fn configure_netplay_dolphin(&self, _extra_args: Vec<String>, _on_close: Arc<dyn Fn() + Send + Sync>) -> BoxFuture<'static, ModsResult<()>> {
        async { Err(not_a_function("configureDolphin")) }.boxed()
    }
    fn launch_mods_dolphin(&self, build: Value, room: Option<ModsRoomArg>, on_close: OnClose, offline: Option<ModsOfflineSaves>) -> BoxFuture<'static, ModsResult<()>> {
        match room {
            Some(arg) => self.launches.lock().unwrap().push(serde_json::to_value(&arg).unwrap()),
            None => self.offline.lock().unwrap().push((build, offline)),
        }
        self.closers.lock().unwrap().push(on_close);
        async { Ok(()) }.boxed()
    }
    fn is_downloaded_card(&self, _sd_path: Option<&str>) -> bool {
        false
    }
    fn netplay_launcher_dol(&self) -> ModsResult<String> {
        Err(not_a_function("getInstallation"))
    }
}

/// A server's store of packs (room saves, card listings) in a map.
#[derive(Clone, Default)]
struct SaveServer(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl RoomSaveStore for SaveServer {
    fn upload(&self, _uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        self.0.lock().unwrap().insert(key.to_owned(), pack);
        async { Ok(()) }.boxed()
    }
    fn fetch(&self, _uid: &str, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        let found = self.0.lock().unwrap().get(key).cloned();
        async move { Ok(found) }.boxed()
    }
}

impl SaveServer {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// `manager()`'s optional arguments.
#[derive(Default)]
struct Opts {
    settings: Option<Value>,
    room: Option<Arc<Mutex<Value>>>,
    /// The room lookup itself, in place of `room`'s.
    lookup_room: Option<LookupRoomFn>,
    code_database: Option<CodeDatabaseFn>,
    sd_hash: Option<SdHashFn>,
    listings: Option<Arc<dyn SdListingStore>>,
    saves: Option<(Arc<dyn RoomSaveStore>, CollectVffFn)>,
}

struct M {
    mods: ModsManager,
    settings: Arc<Mutex<Value>>,
    launches: Launches,
    offline: Offline,
    closers: Closers,
}

impl M {
    fn builds(&self) -> Vec<Value> {
        self.settings.lock().unwrap()["modBuilds"].as_array().cloned().unwrap_or_default()
    }
    fn plain_builds(&self) -> Vec<Value> {
        self.builds().into_iter().map(ppo_ipc::js::plain).collect()
    }
    fn settings_value(&self) -> Value {
        self.settings.lock().unwrap().clone()
    }
    /// `(m.settings.settings).isoPath = iso`.
    fn set_iso(&self, iso: Value) {
        self.settings.lock().unwrap()["settings"].as_object_mut().unwrap().insert("isoPath".into(), iso);
    }
    fn launches(&self) -> Vec<Value> {
        self.launches.lock().unwrap().clone()
    }
    fn offline(&self) -> Vec<(Value, Option<ModsOfflineSaves>)> {
        self.offline.lock().unwrap().clone()
    }
    fn state(&self) -> Value {
        serde_json::to_value(self.mods.get_state()).unwrap()
    }
    /// Closes the Dolphins launched (their rooms' polls stop).
    async fn close_all(&self) {
        let closers: Vec<OnClose> = self.closers.lock().unwrap().drain(..).collect();
        for close in closers {
            close().await;
        }
    }
    /// The list once refreshed, with the checks it started done.
    async fn refreshed(&self) -> Vec<Value> {
        self.mods.refresh_built_in().await;
        for b in self.builds().into_iter().filter(|b| truthy(&b["builtIn"])) {
            self.mods.hash_build(b["id"].as_str().unwrap()).await.unwrap();
        }
        self.plain_builds()
    }
    fn find(&self, pred: impl Fn(&Value) -> bool) -> Option<Value> {
        self.plain_builds().into_iter().find(|b| pred(b))
    }
}

impl Rig {
    fn new() -> Rig {
        Rig {
            tmp: TempDir::new("mods-manager-"),
            netplay_running: Arc::new(AtomicBool::new(false)),
            disc_calls: Arc::new(AtomicUsize::new(0)),
            disc_once: Arc::new(Mutex::new(VecDeque::new())),
            read_calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    fn p(&self, parts: &[&str]) -> String {
        self.tmp.join(parts)
    }

    fn user(&self) -> String {
        self.p(&["netplay", "User"])
    }

    /// A game hashed by a launcher before 82db6b5e (build hash v3, the disc's contents' SHA-1).
    async fn old_build(&self, id: &str, over: Value) -> Value {
        let disc_path = self.p(&[&format!("{id}.iso")]);
        std::fs::write(&disc_path, id).unwrap();
        let key = build_hash_key(&BuildPaths { disc_path: disc_path.clone(), launcher_path: None, sd_path: None }).await.unwrap();
        let key = format!("v3|{}", key.split_once('|').unwrap().1);
        let mut build = json!({
            "id": id,
            "name": id,
            "autoName": false,
            "discPath": disc_path,
            "launcherPath": null,
            "sdPath": null,
            "gameId": "RSBE01",
            "revision": 1,
            "platform": "wii",
            "hash": format!("{:0<64}", format!("{id}-v3")),
            "parts": { "disc": OLD_DISC, "launcher": null, "sd": false, "sdCard": null },
            "hashKey": key,
        });
        merge(&mut build, over);
        build
    }

    fn manager(&self, builds: Vec<Value>, opts: Opts) -> M {
        let settings = opts.settings.unwrap_or_else(|| json!({ "modBuilds": builds }));
        let settings = Arc::new(Mutex::new(settings));
        let launches: Launches = Arc::default();
        let offline: Offline = Arc::default();
        let closers: Closers = Arc::default();
        let dolphin = Dolphin {
            user: self.user(),
            running: self.netplay_running.clone(),
            launches: launches.clone(),
            offline: offline.clone(),
            closers: closers.clone(),
        };
        let mut options = ModsManagerOptions::new(Arc::new(|| async { Ok("DolphinTool".to_owned()) }.boxed()));
        let room = opts.room.unwrap_or_else(|| Arc::new(Mutex::new(Value::Null)));
        options.lookup_room = Some(opts.lookup_room.unwrap_or_else(|| {
            Arc::new(move |_uid, _code| {
                let room = room.lock().unwrap().clone();
                async move { Ok(if room.is_null() { None } else { Some(room) }) }.boxed()
            })
        }));
        // An SD card's root: every card the same unless a test tells them apart.
        options.sd_hash = Some(opts.sd_hash.unwrap_or_else(|| Arc::new(|_tool, _sd, _user, _progress| async { Ok("card".to_owned()) }.boxed())));
        options.listings = opts.listings;
        // The player's own Dolphin: never this machine's.
        let own = self.p(&["own Dolphin"]);
        options.own_dolphin_folders = Some(Arc::new(move || vec![own.clone()]));
        options.code_database = Some(opts.code_database.unwrap_or_else(|| Arc::new(|_id| async { Ok(None) }.boxed())));
        match opts.saves {
            Some((store, collect_vff)) => {
                options.room_saves = Some(store);
                options.collect_vff = Some(collect_vff);
            }
            None => options.collect_vff = Some(Arc::new(|_| async { Ok(None) }.boxed())),
        }
        let read_calls = self.read_calls.clone();
        options.read_disc_info = Some(Arc::new(move |_tool, _disc| {
            read_calls.fetch_add(1, Ordering::SeqCst);
            async {
                Ok(DiscInfo {
                    game_id: "RSBE01".into(),
                    title: "Super Smash Bros. Brawl".into(),
                    revision: 1.0,
                    platform: DiscPlatform::Wii,
                    title_id: Some("0001000052534245".into()),
                })
            }
            .boxed()
        }));
        let disc_calls = self.disc_calls.clone();
        let disc_once = self.disc_once.clone();
        options.disc_identity = Some(Arc::new(move |_tool, _disc, _progress| {
            disc_calls.fetch_add(1, Ordering::SeqCst);
            let answer = disc_once.lock().unwrap().pop_front().unwrap_or_else(|| BRAWL_NTSC_U_DISC.to_owned());
            async move { Ok(answer) }.boxed()
        }));
        let mods = ModsManager::new(Arc::new(Settings(settings.clone())), Arc::new(dolphin), options);
        M { mods, settings, launches, offline, closers }
    }
}

// ---------------------------------------------------------------------------------------------
// JavaScript object helpers.

/// `{ ...base, ...over }`: a key of `over` keeps its place in `base`, a new one goes last.
fn merge(base: &mut Value, over: Value) {
    let map = base.as_object_mut().unwrap();
    for (k, v) in over.as_object().cloned().unwrap_or_default() {
        map.insert(k, v);
    }
}

fn with(base: &Value, over: Value) -> Value {
    let mut out = base.clone();
    merge(&mut out, over);
    out
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Object(_) => !ppo_ipc::js::is_undefined(v),
        Value::Array(_) => true,
    }
}

fn s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_else(|| panic!("{key} of {v}")).to_owned()
}

/// The key is there with a value (`toHaveProperty`).
fn has(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(|x| !ppo_ipc::js::is_undefined(x))
}

/// `toMatchObject`: every key of `expected` in `actual` with a matching value; arrays element for
/// element; `ANY_STRING` is any string.
fn matches(actual: &Value, expected: &Value) -> bool {
    match expected {
        Value::String(e) if e == ANY_STRING => actual.is_string(),
        Value::Object(e) => {
            let Some(a) = actual.as_object() else { return false };
            e.iter().all(|(k, ev)| match a.get(k) {
                Some(av) => matches(av, ev),
                None => false,
            })
        }
        Value::Array(e) => actual.as_array().is_some_and(|a| a.len() == e.len() && a.iter().zip(e).all(|(av, ev)| matches(av, ev))),
        other => actual == other,
    }
}

#[track_caller]
fn assert_match(actual: &Value, expected: Value) {
    let actual = ppo_ipc::js::plain(actual.clone());
    assert!(matches(&actual, &expected), "{actual:#}\ndoes not match\n{expected:#}");
}

/// `build.hashKey = await buildHashKey(build)`.
async fn rekey(build: &mut Value) {
    let paths = BuildPaths {
        disc_path: s(build, "discPath"),
        launcher_path: build["launcherPath"].as_str().map(str::to_owned),
        sd_path: build["sdPath"].as_str().map(str::to_owned),
    };
    build["hashKey"] = json!(build_hash_key(&paths).await.unwrap());
}

fn combine(disc: &str, launcher: Option<&str>, sd: bool) -> String {
    combine_build_hash(&ModBuildParts { disc: disc.into(), launcher: launcher.map(str::to_owned), sd, sd_card: None, codes: None })
}

fn parts_of(build: &Value) -> ModBuildParts {
    serde_json::from_value(ppo_ipc::js::plain(build["parts"].clone())).unwrap()
}

fn mkdir(dir: &str) {
    std::fs::create_dir_all(dir).unwrap();
}

fn write(file: &str, text: impl AsRef<[u8]>) {
    if let Some(parent) = std::path::Path::new(file).parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(file, text).unwrap();
}

fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// `readdir(dir).catch(() => [])`.
fn names_or_none(dir: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// `readdir(dir, { recursive: true })`, with `/`, sorted.
fn list(dir: &str) -> Vec<String> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let rel = entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push(rel);
            if entry.file_type().unwrap().is_dir() {
                walk(root, &entry.path(), out);
            }
        }
    }
    let mut out = Vec::new();
    walk(std::path::Path::new(dir), std::path::Path::new(dir), &mut out);
    out.sort();
    out
}

/// `vi.waitFor`: the condition checked until it holds, giving up after `ms`.
async fn wait_for(mut cond: impl FnMut() -> bool, ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    loop {
        if cond() {
            return;
        }
        assert!(Instant::now() < deadline, "waited {ms} ms for a condition that did not come");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

const WAIT: u64 = 10_000;

fn host_opts(build_id: &str, uid: Option<&str>, search: Option<bool>) -> ModsHostOptions {
    ModsHostOptions { build_id: build_id.into(), public: true, uid: uid.map(str::to_owned), search, tournament: None, disc_only: None }
}

fn join_opts(build_id: &str, code: &str, uid: &str) -> ModsJoinOptions {
    ModsJoinOptions { build_id: build_id.into(), code: code.into(), uid: Some(uid.into()), sd_sync: None, disc_only: None, search: None, trust_host: None }
}

fn shared(v: Value) -> Arc<Mutex<Value>> {
    Arc::new(Mutex::new(v))
}

fn room_codes(arg: &Value) -> Vec<RoomCode> {
    serde_json::from_value(arg["codes"].clone()).unwrap()
}

// ---------------------------------------------------------------------------------------------

mod play_offline {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn plays_the_game_alone_on_its_rooms_save_a_wii_games_store_as_its_nand_a_gamecube_games_card() {
        let r = Rig::new();
        let mut wii = r.old_build("rex", json!({})).await;
        rekey(&mut wii).await;
        let mut gc = r.old_build("melee", json!({ "platform": "gamecube", "gameId": "GALE01" })).await;
        rekey(&mut gc).await;
        let m = r.manager(vec![wii.clone(), gc.clone()], Opts::default());
        let user = r.user();
        m.mods.play_offline("rex").await.unwrap();
        assert!(m.launches().is_empty());
        let offline = m.offline();
        assert_eq!(offline.len(), 1);
        assert_eq!(offline[0].0["id"], "rex");
        assert_eq!(offline[0].1, Some(ModsOfflineSaves::WiiNand(save_store_dir(&user, &s(&wii, "hash")))));
        assert_match(&m.state(), json!({ "running": true, "offline": true, "runningBuildId": "rex" }));
        // One Dolphin at a time.
        assert!(m.mods.play_offline("melee").await.unwrap_err().message.contains("already open"));
        m.close_all().await;
        assert_match(&m.state(), json!({ "running": false, "offline": false }));
        m.mods.play_offline("melee").await.unwrap();
        let card = node_path::join(&[&save_store_dir(&user, &s(&gc, "hash")), "GC"]);
        let offline = m.offline();
        assert_eq!(offline[1].0["id"], "melee");
        assert_eq!(offline[1].1, Some(ModsOfflineSaves::GcCard(card.clone())));
        assert!(std::fs::read_dir(&card).unwrap().next().is_none());
        m.close_all().await;
    }
}

mod lobby_saves_of_every_game {
    use super::*;

    struct Lobby {
        host: Value,
        starter: Value,
        server: SaveServer,
    }

    async fn lobby_of(r: &Rig, mut build: Value, files: &[(String, String)], folder: impl Fn(&str) -> String) -> Lobby {
        rekey(&mut build).await;
        let server = SaveServer::default();
        let room = shared(json!({
            "code": "SAVE",
            "build": { "hash": "", "name": build["name"] },
            "hostName": "ANGE",
            "players": 1,
            "open": 4,
        }));
        // No P+ NetplaySave: only a Brawl game needs its empty collect.vff.
        let m = r.manager(
            vec![build.clone()],
            Opts { room: Some(room.clone()), saves: Some((Arc::new(server.clone()), Arc::new(|_| async { Ok(None) }.boxed()))), ..Opts::default() },
        );
        let dir = folder(&s(&build, "hash"));
        for (name, text) in files {
            write(&node_path::join(&[&dir, name]), text);
        }
        let id = s(&build, "id");
        m.mods.host(host_opts(&id, Some("host"), None)).await.unwrap();
        let host = m.launches()[0].clone();
        m.close_all().await;
        {
            let mut room = room.lock().unwrap();
            room["build"] = host["build"].clone();
            room["started"] = json!(false);
        }
        assert_eq!(m.mods.join(join_opts(&id, "SAVE", "starter")).await.unwrap(), ModsJoinResult::Joining);
        let starter = m.launches()[1].clone();
        m.close_all().await;
        Lobby { host, starter, server }
    }

    fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
    }

    fn pack_names(server: &SaveServer, key: &str) -> Vec<String> {
        unpack_room_save(&server.get(key).unwrap(), key).unwrap().into_iter().map(|f| f.name).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn send_a_wii_games_whole_save_sub_folders_too_and_no_collect_vff() {
        let r = Rig::new();
        const NSMBW: &str = "00010000534d4e45";
        let user = r.user();
        let build = r.old_build("nsmbw", json!({ "gameId": "SMNE01", "titleId": NSMBW })).await;
        let l = lobby_of(&r, build, &files(&[("nsmb.dat", "world 9 open"), ("Banner.bin", "banner"), ("sub/a.dat", "deeper")]), |hash| {
            title_data_dir(&save_store_dir(&user, hash), NSMBW).unwrap()
        })
        .await;
        assert_match(&l.host, json!({ "lobby": true, "start_save": ANY_STRING, "start_save_is_store": true }));
        let key = s(&l.host["build"], "save");
        assert_eq!(pack_names(&l.server, &key), ["Banner.bin", "nsmb.dat", "sub/a.dat"]);
        assert_match(&l.starter, json!({ "starter": true, "start_save": ANY_STRING }));
        for dir in [s(&l.host, "start_save"), s(&l.starter, "start_save")] {
            assert_eq!(list(&dir), ["Banner.bin", "nsmb.dat", "sub", "sub/a.dat"]);
            assert_eq!(read(&node_path::join(&[&dir, "nsmb.dat"])), "world 9 open");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn send_a_gamecube_games_memory_card_saves() {
        let r = Rig::new();
        let user = r.user();
        let build = r.old_build("melee", json!({ "platform": "gamecube", "gameId": "GALE01" })).await;
        let l = lobby_of(
            &r,
            build,
            &files(&[("01-GALE-SuperSmashBros0110290334.gci", "everything unlocked"), ("MC_SYSTEM_AREA", "the card's header")]),
            |hash| node_path::join(&[&save_store_dir(&user, hash), "GC"]),
        )
        .await;
        assert_match(&l.host, json!({ "start_save_is_store": true }));
        for dir in [s(&l.host, "start_save"), s(&l.starter, "start_save")] {
            assert_eq!(list(&dir), ["01-GALE-SuperSmashBros0110290334.gci"]);
        }
    }

    /// A store whose upload lands when the test says so.
    #[derive(Clone, Default)]
    struct HeldServer {
        server: SaveServer,
        pending: Arc<Mutex<Option<(String, Vec<u8>, tokio::sync::oneshot::Sender<()>)>>>,
    }

    impl RoomSaveStore for HeldServer {
        fn upload(&self, _uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
            let (tx, rx) = tokio::sync::oneshot::channel();
            *self.pending.lock().unwrap() = Some((key.to_owned(), pack, tx));
            async move {
                let _ = rx.await;
                Ok(())
            }
            .boxed()
        }
        fn fetch(&self, uid: &str, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
            self.server.fetch(uid, key)
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_the_room_without_waiting_for_the_saves_upload() {
        // Create room held on the upload of the host's save to the accounts server, Dolphin not started, until the
        // upload failed (board card, 2026-12-08): the room opens now, the upload going on beside it.
        let r = Rig::new();
        const NSMBW: &str = "00010000534d4e45";
        let mut build = r.old_build("nsmbw", json!({ "gameId": "SMNE01", "titleId": NSMBW })).await;
        rekey(&mut build).await;
        let store = HeldServer::default();
        let m = r.manager(vec![build.clone()], Opts { saves: Some((Arc::new(store.clone()), Arc::new(|_| async { Ok(None) }.boxed()))), ..Opts::default() });
        let data = title_data_dir(&save_store_dir(&r.user(), &s(&build, "hash")), NSMBW).unwrap();
        write(&node_path::join(&[&data, "nsmb.dat"]), "world 9 open");
        m.mods.host(host_opts("nsmbw", Some("host"), None)).await.unwrap();
        let host = m.launches()[0].clone();
        assert_match(&host, json!({ "lobby": true, "start_save": ANY_STRING }));
        assert_eq!(store.server.len(), 0);
        // land(): (the upload is called from a task of its own here; it is waited for first)
        wait_for(|| store.pending.lock().unwrap().is_some(), WAIT).await;
        let (key, pack, tx) = store.pending.lock().unwrap().take().unwrap();
        store.server.0.lock().unwrap().insert(key, pack);
        let _ = tx.send(());
        let key = s(&host["build"], "save");
        assert_eq!(pack_names(&store.server, &key), ["nsmb.dat"]);
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_with_none_when_the_save_cannot_go_whole() {
        let r = Rig::new();
        const TVC: &str = "0001000053544b45";
        let user = r.user();
        let many: Vec<(String, String)> = (0..129).map(|i| (format!("File{i}.bin"), "x".to_owned())).collect();
        let build = r.old_build("tvc", json!({ "gameId": "STKE08", "titleId": TVC })).await;
        let l = lobby_of(&r, build, &many, |hash| title_data_dir(&save_store_dir(&user, hash), TVC).unwrap()).await;
        assert!(!has(&l.host, "start_save"));
        assert!(!has(&l.host["build"], "save"));
        // The store's save is not kept over: the game played none of it.
        assert!(!has(&l.host, "start_save_is_store"));
        assert!(!has(&l.starter, "start_save"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keep_a_gamecube_hosts_first_save_when_its_card_has_none_yet() {
        // Bug report #725 (MAGI#806, launcher 0.2.48: Kirby Air Ride hosted with 3 others kept no save): with
        // no save in the store the host started like every starter, from an empty card that was never written back, so
        // the store never got a first save. The empty store is the host's start: its game keeps what it writes.
        let r = Rig::new();
        let user = r.user();
        let build = r.old_build("kar", json!({ "platform": "gamecube", "gameId": "GKYE01" })).await;
        let l = lobby_of(&r, build, &[], |hash| node_path::join(&[&save_store_dir(&user, hash), "GC"])).await;
        assert_match(&l.host, json!({ "lobby": true, "start_save_is_store": true }));
        assert!(!has(&l.host, "start_save"));
        assert!(!has(&l.host["build"], "save"));
        assert!(!has(&l.starter, "start_save"));
        assert!(!has(&l.starter, "start_save_is_store"));
    }
}

mod rehash_changed {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn hashes_again_a_game_an_older_launcher_hashed_so_rooms_of_its_disc_match_it() {
        let r = Rig::new();
        let m = r.manager(vec![r.old_build("pplus", json!({})).await], Opts::default());
        m.mods.rehash_changed().await;
        let build = m.plain_builds()[0].clone();
        assert_eq!(build["parts"]["disc"], BRAWL_NTSC_U_DISC);
        assert_eq!(s(&build, "hash"), combine(BRAWL_NTSC_U_DISC, None, false));
        let mut keyed = build.clone();
        rekey(&mut keyed).await;
        ppo_common::assert_json_eq!(build["hashKey"], keyed["hashKey"]);
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn runs_once_not_at_the_next_start_even_for_a_game_whose_files_changed_or_that_failed() {
        let r = Rig::new();
        let pplus = r.old_build("pplus", json!({})).await;
        let gone = r.old_build("gone", json!({ "discPath": r.p(&["unplugged", "gone.iso"]) })).await;
        let first = r.manager(vec![pplus.clone(), gone.clone()], Opts::default());
        first.mods.rehash_changed().await;
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 1);
        assert_eq!(first.settings_value()["modsHashVersion"], BUILD_HASH_VERSION);
        ppo_common::assert_json_eq!(first.plain_builds()[1], gone);

        // The next start: P+'s disc changed since (it is hashed at its next Host or Join, not now).
        write(&s(&pplus, "discPath"), "changed");
        r.disc_calls.store(0, Ordering::SeqCst);
        let next = r.manager(first.builds(), Opts { settings: Some(first.settings_value()), ..Opts::default() });
        next.mods.rehash_changed().await;
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leaves_a_game_hashed_by_this_launcher() {
        let r = Rig::new();
        let mut current = r.old_build("current", json!({})).await;
        rekey(&mut current).await;
        let m = r.manager(vec![current.clone()], Opts::default());
        m.mods.rehash_changed().await;
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 0);
        ppo_common::assert_json_eq!(m.plain_builds(), vec![current]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_both_of_two_games_that_are_now_one_disc_brawl_rev_1_and_rev_2() {
        let r = Rig::new();
        let m = r.manager(vec![r.old_build("rev1", json!({})).await, r.old_build("rev2", json!({ "revision": 2 })).await], Opts::default());
        m.mods.rehash_changed().await;
        let builds = m.plain_builds();
        assert_eq!(builds.iter().map(|b| s(b, "id")).collect::<Vec<_>>(), ["rev1", "rev2"]);
        assert!(builds.iter().all(|b| b["parts"]["disc"] == BRAWL_NTSC_U_DISC));
    }
}

mod check_files {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn names_the_files_of_a_game_that_are_no_longer_where_they_were_picked_play_opens_its_edit_window_on_them() {
        let r = Rig::new();
        let sd_path = r.p(&["sd.raw"]);
        write(&sd_path, "card");
        let moved = r.old_build("moved", json!({ "launcherPath": r.p(&["gone", "boot.dol"]), "sdPath": sd_path })).await;
        let m = r.manager(vec![moved.clone(), r.old_build("fine", json!({})).await], Opts::default());
        assert_eq!(m.mods.check_files("fine").await.unwrap().missing, []);
        assert_eq!(m.mods.check_files("moved").await.unwrap().missing, [ModBuildFile::Launcher]);
        std::fs::remove_file(s(&moved, "discPath")).unwrap();
        std::fs::remove_file(&sd_path).unwrap();
        assert_eq!(m.mods.check_files("moved").await.unwrap().missing, [ModBuildFile::Disc, ModBuildFile::Launcher, ModBuildFile::Sd]);
    }
}

mod brawl_mods_on_the_settings_disc {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn move_to_the_brawl_disc_set_in_settings_with_their_hash_another_game_keeps_its_disc() {
        let r = Rig::new();
        let settings_disc = r.p(&["Brawl (Rev 2).rvz"]);
        write(&settings_disc, "rev 2");
        let mut built_in = r.old_build("brawl", json!({ "builtIn": true, "builtInGame": "brawl", "discPath": settings_disc })).await;
        built_in["parts"] = json!({ "disc": BRAWL_NTSC_U_DISC, "launcher": null, "sd": false, "sdCard": null });
        let mut rex = r.old_build("rex", json!({ "launcherPath": r.p(&["rex.elf"]) })).await;
        write(&s(&rex, "launcherPath"), "rex");
        rex["parts"] = json!({ "disc": BRAWL_NTSC_U_DISC, "launcher": "rex", "sd": false, "sdCard": null });
        let other = r.old_build("tvc", json!({ "gameId": "STKE08" })).await;
        let m = r.manager(
            vec![],
            Opts { settings: Some(json!({ "modBuilds": [built_in, rex, other], "settings": { "isoPath": settings_disc } })), ..Opts::default() },
        );
        // Its own copy of Brawl is gone: Play finds nothing missing, the game is on the Settings disc.
        std::fs::remove_file(s(&rex, "discPath")).unwrap();
        let files = m.mods.check_files("rex").await.unwrap();
        assert_eq!(files.missing, []);
        assert_eq!(s(&files.build, "discPath"), settings_disc);
        ppo_common::assert_json_eq!(files.build["hash"], rex["hash"]);
        ppo_common::assert_json_eq!(m.find(|b| b["id"] == "tvc").unwrap()["discPath"], other["discPath"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keep_their_disc_while_no_game_on_the_settings_disc_was_checked_as_brawl() {
        let r = Rig::new();
        let settings_disc = r.p(&["unchecked.iso"]);
        write(&settings_disc, "?");
        let mut rex = r.old_build("rex", json!({})).await;
        rex["parts"] = json!({ "disc": BRAWL_NTSC_U_DISC, "launcher": null, "sd": false, "sdCard": null });
        let m = r.manager(vec![], Opts { settings: Some(json!({ "modBuilds": [rex], "settings": { "isoPath": settings_disc } })), ..Opts::default() });
        ppo_common::assert_json_eq!(m.mods.check_files("rex").await.unwrap().build["discPath"], rex["discPath"]);
    }
}

mod a_new_wii_games_save {
    use super::*;

    const BRAWL: &str = "0001000052534245";

    fn brawl_data(root: &str) -> String {
        node_path::join(&[root, "Wii", "title", "00010000", "52534245", "data"])
    }

    /// A Brawl mod's Dolphin folder: its launcher, maybe its SD card, and its own Brawl save.
    fn mod_folder(r: &Rig, name: &str, save: Option<&str>) -> (String, String) {
        let user = r.p(&[name, "User"]);
        let launcher_path = node_path::join(&[&user, "Launcher", "Netplay Launcher.dol"]);
        write(&launcher_path, name);
        mkdir(&brawl_data(&user));
        if let Some(save) = save {
            write(&node_path::join(&[&brawl_data(&user), "autosv0.bin"]), save);
        }
        let sd_path = node_path::join(&[&user, "Wii", "sd.raw"]);
        write(&sd_path, "sd");
        (launcher_path, sd_path)
    }

    async fn new_build(r: &Rig, id: &str, over: Value) -> Value {
        let build = r.old_build(id, with(&json!({ "titleId": BRAWL }), over)).await;
        with(&build, json!({ "hash": null, "parts": null, "hashKey": null }))
    }

    fn store(r: &Rig, hash: &str) -> String {
        title_data_dir(&save_store_dir(&r.user(), hash), BRAWL).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_from_the_save_in_the_mods_dolphin_folder_bug_report_144() {
        let r = Rig::new();
        let (launcher, sd) = mod_folder(&r, "Cobalt 1.33b", Some("my rules"));
        let m = r.manager(vec![new_build(&r, "cobalt", json!({ "launcherPath": launcher, "sdPath": sd })).await], Opts::default());
        m.mods.hash_build("cobalt").await.unwrap();
        let hash = s(&m.plain_builds()[0], "hash");
        assert_eq!(read(&node_path::join(&[&store(&r, &hash), "autosv0.bin"])), "my rules");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leaves_a_save_the_store_has_and_a_mod_folder_with_no_save() {
        let r = Rig::new();
        let (launcher, sd) = mod_folder(&r, "Cobalt", Some("theirs"));
        let cobalt = new_build(&r, "cobalt", json!({ "launcherPath": launcher, "sdPath": sd })).await;
        let (fresh_launcher, _) = mod_folder(&r, "Fresh", None);
        let fresh = new_build(&r, "fresh", json!({ "launcherPath": fresh_launcher })).await;
        let m = r.manager(vec![cobalt, fresh], Opts::default());
        let hash = combine(BRAWL_NTSC_U_DISC, Some(&sha256_hex(b"Cobalt")), true);
        write(&node_path::join(&[&store(&r, &hash), "autosv0.bin"]), "from rooms");
        m.mods.hash_build("cobalt").await.unwrap();
        m.mods.hash_build("fresh").await.unwrap();
        let builds = m.plain_builds();
        assert_eq!(s(&builds[0], "hash"), hash);
        assert_eq!(read(&node_path::join(&[&store(&r, &hash), "autosv0.bin"])), "from rooms");
        assert_eq!(names_or_none(&store(&r, &s(&builds[1], "hash"))), Vec::<String>::new());
        // The edit window offers the mod folder's save while the store's is another one.
        let offered = m.mods.save_info("cobalt").await.unwrap().unwrap().own_dolphin.unwrap().unwrap();
        assert_eq!(offered.near, Some(true));
        assert_eq!(offered.folder, brawl_data(&r.p(&["Cobalt", "User"])));
        m.mods.import_save("cobalt", &offered.folder).await.unwrap();
        assert_eq!(read(&node_path::join(&[&store(&r, &hash), "autosv0.bin"])), "theirs");
        assert_eq!(m.mods.save_info("cobalt").await.unwrap().unwrap().own_dolphin, Some(None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_a_plain_disc_from_the_save_in_the_players_own_dolphin_not_brawl_bug_report_193() {
        let r = Rig::new();
        const TVC: &str = "0001000053544b45";
        let own = r.p(&["own Dolphin", "Wii", "title", "00010000"]);
        write(&node_path::join(&[&own, "53544b45", "data", "save.dat"]), "everyone unlocked");
        write(&node_path::join(&[&own, "52534245", "data", "autosv0.bin"]), "NoTap");
        // (The mocked disc check gives both discs one hash: one list each.)
        let brawl_list = r.manager(vec![new_build(&r, "brawl", json!({})).await], Opts::default());
        brawl_list.mods.hash_build("brawl").await.unwrap();
        assert_eq!(names_or_none(&store(&r, &s(&brawl_list.plain_builds()[0], "hash"))), Vec::<String>::new());
        let m = r.manager(vec![new_build(&r, "tvc", json!({ "gameId": "STKE08", "titleId": TVC })).await], Opts::default());
        m.mods.hash_build("tvc").await.unwrap();
        let tvc = m.plain_builds()[0].clone();
        let tvc_store = title_data_dir(&save_store_dir(&r.user(), &s(&tvc, "hash")), TVC).unwrap();
        assert_eq!(read(&node_path::join(&[&tvc_store, "save.dat"])), "everyone unlocked");
        // The edit window offers it only while the store's save is another one.
        assert_eq!(m.mods.save_info("tvc").await.unwrap().unwrap().own_dolphin, Some(None));
        write(&node_path::join(&[&tvc_store, "save.dat"]), "new save from a room");
        let offered = m.mods.save_info("tvc").await.unwrap().unwrap().own_dolphin.unwrap().unwrap();
        assert_eq!(offered.folder, node_path::join(&[&own, "53544b45", "data"]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_starts_from_p_pluss_save_a_card_in_the_netplay_user_folder() {
        let r = Rig::new();
        let pplus = r.user();
        write(&node_path::join(&[&brawl_data(&pplus), "autosv0.bin"]), "NoTap");
        let sd_path = node_path::join(&[&pplus, "Wii", "sd.raw"]);
        write(&sd_path, "sd");
        let m = r.manager(vec![new_build(&r, "brawl", json!({ "sdPath": sd_path })).await], Opts::default());
        m.mods.hash_build("brawl").await.unwrap();
        assert_eq!(names_or_none(&store(&r, &s(&m.plain_builds()[0], "hash"))), Vec::<String>::new());
    }
}

mod join_by_code {
    use super::*;

    /// A game just added: not checked yet (its check runs in the background).
    async fn unchecked(r: &Rig, id: &str, over: Value) -> Value {
        with(&r.old_build(id, over).await, json!({ "hash": null, "parts": null, "hashKey": null }))
    }

    fn brawl_room(build: Value) -> Value {
        let mut b = json!({
            "hash": combine(BRAWL_NTSC_U_DISC, None, false),
            "name": "Brawl",
            "disc": BRAWL_NTSC_U_DISC,
            "discLabel": "RSBE01",
        });
        merge(&mut b, build);
        json!({ "code": "BKSD", "build": b, "hostName": "ANGE", "players": 1, "open": 4 })
    }

    type Calls = Arc<Mutex<Vec<ModsJoinOptions>>>;

    /// `vi.spyOn(mods, "join")`, answering `joining` (or, unanswered, never expected to be called).
    fn spy(m: &M) -> Calls {
        let calls: Calls = Arc::default();
        let seen = calls.clone();
        m.mods.set_join_hook(Some(Arc::new(move |options| {
            seen.lock().unwrap().push(options);
            async { Ok(ModsJoinResult::Joining) }.boxed()
        })));
        calls
    }

    fn by_code(code: &str) -> ModsJoinByCodeOptions {
        ModsJoinByCodeOptions { uid: "u".into(), code: code.into() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn checks_a_game_not_checked_yet_and_joins_with_it() {
        let r = Rig::new();
        let m = r.manager(vec![unchecked(&r, "brawl", json!({})).await], Opts { room: Some(shared(brawl_room(json!({})))), ..Opts::default() });
        let calls = spy(&m);
        assert_eq!(m.mods.join_by_code(by_code("bksd")).await.unwrap(), ModsJoinResult::Joining);
        assert_eq!(*calls.lock().unwrap(), [join_opts("brawl", "BKSD", "u")]);
    }

    /// Bug report #767: a P+ room's code typed here (the accounts server's 404 `pplus_room`) comes back for the page to
    /// join as a P+ room, not as "Room not found."; a code no room has is still "Room not found.".
    #[tokio::test(flavor = "multi_thread")]
    async fn hands_a_pplus_rooms_code_back_bug_report_767() {
        let r = Rig::new();
        let lookup: LookupRoomFn = Arc::new(|_uid, code| {
            async move {
                match code.as_str() {
                    "ZCCS" => Err(ModsError::named(PPLUS_ROOM_ERROR, "Room not found.")),
                    _ => Ok(None),
                }
            }
            .boxed()
        });
        let m = r.manager(vec![unchecked(&r, "brawl", json!({})).await], Opts { lookup_room: Some(lookup), ..Opts::default() });
        let calls = spy(&m);
        assert_eq!(m.mods.join_by_code(by_code("zccs")).await.unwrap(), ModsJoinResult::PplusRoom { code: "ZCCS".into() });
        ppo_common::assert_json_eq!(
            serde_json::to_value(ModsJoinResult::PplusRoom { code: "ZCCS".into() }).unwrap(),
            json!({ "outcome": "pplus-room", "code": "ZCCS" })
        );
        assert_eq!(m.mods.join_by_code(by_code("JDJN")).await.unwrap_err().message, "Room not found.");
        assert!(calls.lock().unwrap().is_empty());
        assert!(m.launches().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn names_the_players_game_when_only_its_sd_card_keeps_it_out_bug_report_158() {
        let r = Rig::new();
        let room = brawl_room(json!({ "name": "REX", "sd": "card" }));
        let m = r.manager(vec![unchecked(&r, "rex", json!({})).await], Opts { room: Some(shared(room.clone())), ..Opts::default() });
        let calls = spy(&m);
        assert_eq!(
            m.mods.join_by_code(by_code("BKSD")).await.unwrap(),
            ModsJoinResult::NoGame {
                name: "REX".into(),
                hash: s(&brawl_room(json!({}))["build"], "hash"),
                disc_label: Some("RSBE01".into()),
                closest: Some(ModsClosestGame { build_id: "rex".into(), part: "sd".into(), room_has_card: true }),
                // For a catalog game's download (an invite's join, bug report #470).
                room: Some(room),
            }
        );
        assert!(calls.lock().unwrap().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn names_the_players_game_on_another_disc_of_the_rooms_game() {
        let r = Rig::new();
        r.disc_once.lock().unwrap().push_back("ff".repeat(20));
        let m = r.manager(vec![unchecked(&r, "dump", json!({})).await], Opts { room: Some(shared(brawl_room(json!({})))), ..Opts::default() });
        let result = serde_json::to_value(m.mods.join_by_code(by_code("BKSD")).await.unwrap()).unwrap();
        assert_match(&result, json!({ "outcome": "no-game", "closest": { "buildId": "dump", "part": "disc" } }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn joins_with_the_game_the_player_picked_for_the_rooms_mod_joins_with() {
        // Sarah's board, 2026-11-01: two mods on the room's disc, neither the room's own.
        let r = Rig::new();
        let mut builds = Vec::new();
        for id in ["cobalt", "rex"] {
            let launcher_path = r.p(&[id, "launcher.elf"]);
            let sd_path = r.p(&[id, "sd.raw"]);
            write(&launcher_path, id);
            write(&sd_path, id);
            builds.push(unchecked(&r, id, json!({ "launcherPath": launcher_path, "sdPath": sd_path })).await);
        }
        let room = brawl_room(json!({ "name": "REX", "sd": "other card" }));
        let hash = s(&room["build"], "hash");
        let m = r.manager(builds, Opts { room: Some(shared(room)), ..Opts::default() });
        let calls = spy(&m);
        m.mods.join_by_code(by_code("BKSD")).await.unwrap();
        assert_eq!(calls.lock().unwrap().last().unwrap(), &join_opts("cobalt", "BKSD", "u"));

        m.mods.set_room_game(&hash, Some("rex")).await.unwrap();
        let mut games = Map::new();
        games.insert(hash.clone(), json!("rex"));
        ppo_common::assert_json_eq!(m.state()["roomGames"], Value::Object(games));
        m.mods.join_by_code(by_code("BKSD")).await.unwrap();
        assert_eq!(calls.lock().unwrap().last().unwrap(), &join_opts("rex", "BKSD", "u"));

        m.mods.set_room_game(&hash, None).await.unwrap();
        ppo_common::assert_json_eq!(m.state()["roomGames"], json!({}));
        assert!(m.mods.set_room_game(&hash, Some("gone")).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn says_what_each_games_card_would_download_for_the_joins_with_menu() {
        let r = Rig::new();
        let sd_path = r.p(&["card.raw"]);
        write(&sd_path, "card");
        let with_card = r.old_build("rex", json!({ "sdPath": sd_path, "parts": { "disc": OLD_DISC, "launcher": null, "sd": true, "sdCard": "card" } })).await;
        let plain = r.old_build("plain", json!({})).await;
        let m = r.manager(vec![with_card, plain], Opts::default());
        let cards = |root: &str, ids: &[&str]| ModsRoomCardsOptions { uid: "u".into(), room_root: root.into(), build_ids: ids.iter().map(|s| (*s).to_owned()).collect() };
        // The room's card, and no card: nothing to download.
        ppo_common::assert_json_eq!(
            Value::Object(m.mods.check_room_cards(cards("card", &["rex", "plain", "gone"])).await.unwrap()),
            json!({ "rex": { "kind": "same" }, "plain": { "kind": "same" } })
        );
        // Another card whose listing the server does not have: asked without a size.
        ppo_common::assert_json_eq!(Value::Object(m.mods.check_room_cards(cards("other", &["rex"])).await.unwrap()), json!({ "rex": { "kind": "unknown" } }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn says_there_is_no_game_when_the_player_has_none_of_the_rooms_without_reading_other_games() {
        let r = Rig::new();
        let room = brawl_room(json!({}));
        let m = r.manager(vec![unchecked(&r, "mkwii", json!({ "gameId": "RMCE01" })).await], Opts { room: Some(shared(room.clone())), ..Opts::default() });
        assert_eq!(
            m.mods.join_by_code(by_code("BKSD")).await.unwrap(),
            ModsJoinResult::NoGame {
                name: "Brawl".into(),
                hash: s(&room["build"], "hash"),
                disc_label: Some("RSBE01".into()),
                closest: None,
                room: Some(room),
            }
        );
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 0);
    }
}

mod brawl_onlines_own_project_plus {
    use super::*;

    fn dol(r: &Rig) -> String {
        node_path::join(&[&r.user(), "Launcher", "Project+ Netplay Launcher.dol"])
    }

    fn card(r: &Rig) -> String {
        node_path::join(&[&r.user(), "Wii", "sd.raw"])
    }

    fn install_pplus(r: &Rig) -> String {
        write(&dol(r), "launcher");
        write(&card(r), "card");
        let iso = r.p(&["brawl.iso"]);
        write(&iso, "brawl");
        iso
    }

    fn with_iso(builds: Vec<Value>, iso: Value) -> Opts {
        Opts { settings: Some(json!({ "modBuilds": builds, "settings": { "isoPath": iso } })), ..Opts::default() }
    }

    fn ids(builds: &[Value]) -> Vec<String> {
        builds.iter().map(|b| s(b, "id")).collect()
    }

    fn game(id: &str, name: &str, release: &str, launcher_path: Option<&str>, sd_path: &str) -> InstalledGame {
        InstalledGame {
            id: id.into(),
            name: name.into(),
            release: release.into(),
            launcher_path: launcher_path.map(str::to_owned),
            sd_path: sd_path.into(),
            card_root: None,
            card_codes: None,
            own: None,
            save_dir: None,
            missing: None,
            partial: None,
        }
    }

    fn catalog(m: &M, id: &str) -> Value {
        m.find(|b| b["catalogId"] == id).unwrap_or_else(|| panic!("no catalog game {id}"))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_in_the_list_once_p_plus_is_installed_and_the_brawl_disc_set_first_and_checked() {
        let r = Rig::new();
        let mut other = r.old_build("nsmb", json!({ "gameId": "SMNE01" })).await;
        rekey(&mut other).await;
        let m = r.manager(vec![], with_iso(vec![other.clone()], Value::Null));
        ppo_common::assert_json_eq!(m.refreshed().await, vec![other.clone()]);

        let iso = install_pplus(&r);
        ppo_common::assert_json_eq!(m.refreshed().await, vec![other.clone()]);
        m.set_iso(json!(iso));
        let builds = m.refreshed().await;
        let (pplus, brawl) = (builds[0].clone(), builds[1].clone());
        ppo_common::assert_json_eq!(builds[2..].to_vec(), vec![other.clone()]);
        assert_match(
            &pplus,
            json!({
                "name": "Project+ v3.2.1",
                "builtIn": true,
                "autoName": false,
                "discPath": iso,
                "launcherPath": dol(&r),
                "sdPath": card(&r),
                "gameId": "RSBE01",
                "titleId": "0001000052534245",
            }),
        );
        assert_match(&pplus["parts"], json!({ "disc": BRAWL_NTSC_U_DISC, "sd": true, "sdCard": "card" }));
        assert!(!has(&pplus, "builtInGame"));
        // Brawl itself after it: the disc alone, its part P+'s (the disc read once).
        assert_match(
            &brawl,
            json!({
                "name": "Super Smash Bros. Brawl (USA)",
                "builtIn": true,
                "builtInGame": "brawl",
                "discPath": iso,
                "launcherPath": null,
                "sdPath": null,
                "gameId": "RSBE01",
                "hash": combine(BRAWL_NTSC_U_DISC, None, false),
            }),
        );
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 1);

        // Nothing changed: left as it is.
        r.read_calls.store(0, Ordering::SeqCst);
        ppo_common::assert_json_eq!(m.refreshed().await, vec![pplus, brawl, other]);
        assert_eq!(r.read_calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn follows_the_brawl_disc_and_goes_while_there_is_none_back_with_the_same_save_store() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let first = m.refreshed().await[0].clone();
        let rev2 = r.p(&["brawl-rev2.rvz"]);
        write(&rev2, "rev2");
        m.set_iso(json!(rev2));
        let moved = m.refreshed().await[0].clone();
        assert_match(&moved, json!({ "id": first["id"], "discPath": rev2, "builtIn": true }));
        assert_ne!(moved["hashKey"], first["hashKey"]);
        // The same disc's game data: the same hash, so the same save.
        ppo_common::assert_json_eq!(moved["hash"], first["hash"]);

        m.set_iso(Value::Null);
        ppo_common::assert_json_eq!(m.refreshed().await, Vec::<Value>::new());
        m.set_iso(json!(rev2));
        let back = m.refreshed().await[0].clone();
        ppo_common::assert_json_eq!(back["hash"], first["hash"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn added_while_dolphin_is_open_is_checked_once_it_closes_so_rooms_list_it_in_joins_with() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        r.netplay_running.store(true, Ordering::SeqCst);
        m.mods.refresh_built_in().await;
        m.mods.refresh_built_in().await;
        let unchecked = m.plain_builds()[0].clone();
        assert_match(&unchecked, json!({ "builtIn": true, "hash": null, "parts": null }));
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 0);
        let room = ModRoomBuild {
            hash: "r".repeat(64),
            name: "REX".into(),
            disc: Some(BRAWL_NTSC_U_DISC.into()),
            disc_label: Some("RSBE01".into()),
            sd: Some("rex".into()),
            codes: None,
            code_keys: None,
            save: None,
        };
        assert!(match_room(&room, &m.mods.typed_builds(), None, None).choices.is_empty());

        // Closed: the tab asks for the state again, which checks it.
        r.netplay_running.store(false, Ordering::SeqCst);
        m.mods.refresh_built_in().await;
        wait_for(|| truthy(&m.plain_builds()[0]["parts"]), WAIT).await;
        let checked = m.plain_builds()[0].clone();
        assert_match(&checked["parts"], json!({ "disc": BRAWL_NTSC_U_DISC, "sdCard": "card" }));
        let typed = m.mods.typed_builds();
        let choices: Vec<String> = match_room(&room, &typed, None, None).choices.iter().map(|b| b.id.clone()).collect();
        assert_eq!(choices, [s(&checked, "id")]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_the_game_the_player_added_from_the_game_files_folder_add_mod_folder() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let added = json!({
            "id": "added",
            "name": "netplay",
            "discPath": iso,
            "launcherPath": dol(&r),
            "sdPath": card(&r),
            "hash": null,
            "hashKey": null,
        });
        let m = r.manager(vec![], with_iso(vec![added], json!(iso)));
        let builds = m.refreshed().await;
        assert_eq!(builds.len(), 2);
        assert_match(&builds[0], json!({ "id": "added", "name": "Project+ v3.2.1", "builtIn": true }));
    }

    fn elsewhere(r: &Rig, card_text: &str) -> (String, String) {
        let user = r.p(&["P+ Dolphin", "User"]);
        let launcher = node_path::join(&[&user, "Launcher", "Project+ Netplay Launcher.dol"]);
        let sd = node_path::join(&[&user, "Wii", "sd.raw"]);
        write(&launcher, "launcher");
        write(&sd, card_text);
        (launcher, sd)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stays_beside_a_copy_of_p_plus_the_player_added_from_elsewhere_the_same_hash() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let (launcher, sd) = elsewhere(&r, "card");
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let builds = m.refreshed().await;
        let copy = m
            .mods
            .add_build(ModBuildInput { name: String::new(), disc_path: iso.clone(), launcher_path: Some(launcher), sd_path: Some(sd), card_codes: None })
            .await
            .unwrap();
        // The player's copy is the duplicate: it goes, P+ stays.
        let err = m.mods.hash_build(copy["id"].as_str().unwrap()).await.unwrap_err();
        assert!(err.message.contains("already have this game: Project+ v3.2.1"), "{err}");
        assert_eq!(ids(&m.plain_builds()), ids(&builds[..2]));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_a_copy_of_p_plus_the_player_added_from_elsewhere_with_another_sd_card() {
        // Sarah's board, 2026-11-01: a game she had not added took over her new folder's
        // configs. The build hash leaves the card out; rooms tell games by it.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let (launcher, sd) = elsewhere(&r, "my music");
        let sd_hash: SdHashFn = Arc::new(|_tool, sd, _user, _progress| async move { Ok(std::fs::read_to_string(&sd).unwrap()) }.boxed());
        let m = r.manager(vec![], Opts { sd_hash: Some(sd_hash), ..with_iso(vec![], json!(iso)) });
        let pplus = m.refreshed().await[0].clone();
        let copy = m
            .mods
            .add_build(ModBuildInput { name: "My P+".into(), disc_path: iso.clone(), launcher_path: Some(launcher), sd_path: Some(sd), card_codes: None })
            .await
            .unwrap();
        let hashed = m.mods.hash_build(copy["id"].as_str().unwrap()).await.unwrap();
        ppo_common::assert_json_eq!(hashed["hash"], pplus["hash"]);
        assert_eq!(hashed["parts"]["sdCard"], "my music");
        let names: Vec<String> = m.plain_builds().iter().map(|b| s(b, "name")).collect();
        assert_eq!(names, ["Project+ v3.2.1", "Super Smash Bros. Brawl (USA)", "My P+"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cannot_be_removed_or_have_its_files_changed() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let builds = m.refreshed().await;
        let (pplus, brawl) = (s(&builds[0], "id"), s(&builds[1], "id"));
        let err = m.mods.remove_build(&pplus).await.unwrap_err();
        assert!(err.message.contains("Project+ v3.2.1 is built into Brawl Online"), "{err}");
        let err = m.mods.update_build(&pplus, ModBuildPatch { sd_path: Some(None), ..ModBuildPatch::default() }).await.unwrap_err();
        assert!(err.message.contains("Brawl Online's own"), "{err}");
        let err = m.mods.remove_build(&brawl).await.unwrap_err();
        assert!(err.message.contains("Brawl (USA) is built into Brawl Online"), "{err}");
        let err = m.mods.update_build(&brawl, ModBuildPatch { name: Some("Mine".into()), ..ModBuildPatch::default() }).await.unwrap_err();
        assert!(err.message.contains("Brawl Online's own"), "{err}");
        ppo_common::assert_json_eq!(m.plain_builds(), builds);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn never_has_its_sd_card_overwritten_by_a_rooms() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let pplus = s(&m.refreshed().await[0], "id");
        let join = ModsJoinOptions { sd_sync: Some(ModsSdChoice::Overwrite), ..join_opts(&pplus, "BKSD", "u") };
        assert_eq!(m.mods.join(join).await.unwrap(), ModsJoinResult::Joining);
        let launches = m.launches();
        assert_eq!(launches.len(), 1);
        assert_match(&launches[0], json!({ "join": "BKSD", "sd_sync": "yes" }));
        // Dolphin's own question too.
        mkdir(&node_path::join(&[&r.user(), "Online"]));
        m.mods.request(ModRoomRequest::SdSync { choice: "overwrite".into() }).await.unwrap();
        let request: Value = serde_json::from_str(&read(&node_path::join(&[&r.user(), "Online", "mods-request.json"]))).unwrap();
        assert_match(&request, json!({ "op": "sd-sync", "choice": "yes" }));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plays_a_room_of_the_plain_brawl_disc_with_the_built_in_brawl() {
        // Sarah's board, 2026-10-30: a plain Brawl room showed "SD card: - x" to a player whose only
        // game on the disc was P+ (with no SD card it could simply be off). Since
        // 2026-11-24 Brawl itself is built in, so no game is added for it.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let hash = combine(BRAWL_NTSC_U_DISC, None, false);
        let room = json!({
            "code": "BKSD",
            "build": { "hash": hash, "name": "Super Smash Bros. Brawl", "disc": BRAWL_NTSC_U_DISC, "discLabel": "RSBE01", "sd": "" },
            "hostName": "ANGE",
            "players": 1,
            "open": 4,
            "started": false,
        });
        let m = r.manager(vec![], Opts { room: Some(shared(room)), ..with_iso(vec![], json!(iso)) });
        let brawl = m.refreshed().await[1].clone();
        assert_match(&brawl, json!({ "builtInGame": "brawl", "hash": hash }));
        r.disc_calls.store(0, Ordering::SeqCst);
        assert_eq!(m.mods.join_by_code(ModsJoinByCodeOptions { uid: "u".into(), code: "BKSD".into() }).await.unwrap(), ModsJoinResult::Joining);
        assert_eq!(m.builds().len(), 2);
        let launches = m.launches();
        assert_eq!(launches.len(), 1);
        assert_match(&launches[0], json!({ "join": "BKSD", "build": { "hash": hash }, "starter": true }));
        assert_eq!(r.disc_calls.load(Ordering::SeqCst), 0);
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_the_disc_only_brawl_the_player_added_with_its_codes() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let codes = json!({
            "on": [{ "name": "Mine", "kind": "gecko", "lines": ["04001234 00000001"], "source": "yours" }],
            "yours": [],
            "changed": true,
        });
        // Another file of the disc, checked: it becomes the built-in Brawl, on the Settings disc.
        let mine = r
            .old_build("mine", json!({ "name": "My Brawl", "parts": { "disc": BRAWL_NTSC_U_DISC, "launcher": null, "sd": false, "sdCard": null }, "codes": codes }))
            .await;
        let nsmb = r.old_build("nsmb", json!({ "gameId": "SMNE01" })).await;
        let m = r.manager(vec![], with_iso(vec![nsmb, mine], json!(iso)));
        let builds = m.refreshed().await;
        assert_eq!(builds.len(), 3);
        assert_eq!(ids(&builds[1..]), ["mine", "nsmb"]);
        assert_match(&builds[1], json!({ "name": "Super Smash Bros. Brawl (USA)", "builtInGame": "brawl", "discPath": iso, "codes": codes }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn runs_the_recommended_codes_in_its_rooms() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let builds = m.refreshed().await;
        m.mods.host(host_opts(&s(&builds[1], "id"), None, None)).await.unwrap();
        let names: Vec<String> = room_codes(&m.launches()[0]).into_iter().map(|c| c.name).collect();
        assert!(names.contains(&"Global Brawl Netplay Settings V1".to_owned()));
        assert!(names.contains(&"Global Brawl Netplay Settings V2".to_owned()));
        assert_match(&m.plain_builds()[1]["codes"], json!({ "changed": false }));
        m.close_all().await;
        // P+ runs its own (its launcher's code handler).
        m.mods.host(host_opts(&s(&builds[0], "id"), None, None)).await.unwrap();
        assert!(!has(&m.launches()[1], "codes"));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn hosts_a_lobby_with_each_codes_key_for_its_members_docs_design_room_lobby_md() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let brawl = m.refreshed().await[1].clone();
        m.mods.host(host_opts(&s(&brawl, "id"), None, None)).await.unwrap();
        let arg = m.launches()[0].clone();
        assert_eq!(arg["lobby"], true);
        let codes = room_codes(&arg);
        assert!(!codes.is_empty());
        let keys: Vec<String> = codes.iter().map(|c| code_key(c.kind, &c.lines)).collect();
        ppo_common::assert_json_eq!(arg["codeKeys"], json!(keys));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_a_lobbys_game_with_the_others_on_codes_from_its_own_lists_else_asks_first() {
        // Sarah's board, 2026-12-04: joining a room that has not started is safe (nothing of the host's comes to the
        // player's machine); joining one that has, or that this player cannot boot as the room does, loads the host's
        // game, and the player is asked first.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let hash = combine(BRAWL_NTSC_U_DISC, None, false);
        let room = shared(json!({
            "code": "LBBY",
            "build": { "hash": hash, "name": "Super Smash Bros. Brawl", "disc": BRAWL_NTSC_U_DISC, "discLabel": "RSBE01", "sd": "" },
            "hostName": "ANGE",
            "players": 1,
            "open": 4,
            "started": false,
        }));
        let m = r.manager(vec![], Opts { room: Some(room.clone()), ..with_iso(vec![], json!(iso)) });
        let brawl = m.refreshed().await[1].clone();
        let brawl_id = s(&brawl, "id");
        let recommended: Vec<ModCode> = m.mods.code_lists(&brawl_id).await.unwrap().lists.recommended.into_iter().take(2).collect();
        let key_of = |c: &ModCode| code_key(c.kind, &c.lines);
        let host_codes = vec!["Host's first".to_owned(), "Host's second".to_owned()];
        {
            let mut room = room.lock().unwrap();
            room["build"]["codes"] = json!(host_codes);
            room["build"]["codeKeys"] = json!(recommended.iter().map(key_of).collect::<Vec<_>>());
        }
        assert_eq!(m.mods.join(join_opts(&brawl_id, "LBBY", "u")).await.unwrap(), ModsJoinResult::Joining);
        let expected_codes: Vec<Value> =
            recommended.iter().enumerate().map(|(i, c)| json!({ "name": host_codes[i], "kind": c.kind, "lines": c.lines })).collect();
        // The room's names, this player's own lines.
        assert_match(&m.launches()[0], json!({ "join": "LBBY", "starter": true, "codes": expected_codes }));
        m.close_all().await;

        // A code this player does not have: asked, then joins after the start (no codes of its own).
        room.lock().unwrap()["build"]["codeKeys"] =
            json!([key_of(&recommended[0]), code_key(ModCodeKind::Gecko, &["04000000 DEADBEEF".to_owned()])]);
        assert_eq!(
            m.mods.join(join_opts(&brawl_id, "LBBY", "u")).await.unwrap(),
            ModsJoinResult::Warning {
                build_id: brawl_id.clone(),
                code: "LBBY".into(),
                host_name: "ANGE".into(),
                codes: host_codes.clone(),
                room_name: Some("Super Smash Bros. Brawl".into()),
                game_name: s(&brawl, "name"),
            }
        );
        assert_eq!(m.launches().len(), 1);
        let trusting = ModsJoinOptions { trust_host: Some(true), ..join_opts(&brawl_id, "LBBY", "u") };
        assert_eq!(m.mods.join(trusting).await.unwrap(), ModsJoinResult::Joining);
        let second = m.launches()[1].clone();
        assert_match(&second, json!({ "join": "LBBY" }));
        assert!(!has(&second, "starter"));
        assert!(!has(&second, "codes"));
        m.close_all().await;

        // Play's join (a stranger's room) never asks: it fails, and Play opens the player's own search room.
        let searching = || ModsJoinOptions { search: Some(true), ..join_opts(&brawl_id, "LBBY", "u") };
        assert!(m.mods.join(searching()).await.unwrap_err().message.contains("Room not found."));
        assert_eq!(m.launches().len(), 2);

        // A room whose game runs (or a server too old to say): asked; Play's join fails.
        room.lock().unwrap()["build"]["codeKeys"] = json!(recommended.iter().map(key_of).collect::<Vec<_>>());
        for started in [Some(true), None] {
            {
                let mut room = room.lock().unwrap();
                match started {
                    Some(started) => room["started"] = json!(started),
                    None => room["started"] = ppo_ipc::js::undefined(),
                }
            }
            let answer = serde_json::to_value(m.mods.join(join_opts(&brawl_id, "LBBY", "u")).await.unwrap()).unwrap();
            assert_match(&answer, json!({ "outcome": "warning" }));
            assert!(m.mods.join(searching()).await.unwrap_err().message.contains("Room not found."));
        }
        assert_eq!(m.launches().len(), 2);
    }

    fn rex_of(r: &Rig, iso: &str) -> Value {
        json!({
            "id": "rex",
            "name": "REX",
            "discPath": iso,
            "launcherPath": null,
            "sdPath": card(r),
            "hash": null,
            "hashKey": null,
        })
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leaves_another_games_overwrite_as_the_player_chose() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![rex_of(&r, &iso)], Value::Null));
        let _ = m.mods.join(ModsJoinOptions { sd_sync: Some(ModsSdChoice::Overwrite), ..join_opts("rex", "BKSD", "u") }).await;
        let launches = m.launches();
        assert_eq!(launches.len(), 1);
        assert_match(&launches[0], json!({ "sd_sync": "overwrite" }));
        m.close_all().await;
    }

    struct Listings {
        listing: Vec<u8>,
        fetched: Mutex<Vec<String>>,
    }

    impl SdListingStore for Listings {
        fn upload(&self, _uid: &str, _root: &str, _listing: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
            async { Ok(()) }.boxed()
        }
        fn fetch(&self, _uid: &str, root: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
            self.fetched.lock().unwrap().push(root.to_owned());
            let listing = self.listing.clone();
            async move { Ok(Some(listing)) }.boxed()
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn hands_dolphin_the_room_cards_listing_the_sd_card_question_fetched() {
        // Sarah's board, 2026-11-14: a joiner of a REX room waited 70 s for the players to send the
        // 2.3 MB list of the room's card, right after the launcher had fetched it for the question.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let root = "e7".repeat(32);
        let room = json!({
            "code": "BKSD",
            "build": { "hash": "r".repeat(64), "name": "REX", "disc": BRAWL_NTSC_U_DISC, "discLabel": "RSBE01", "sd": root },
            "hostName": "NEST",
            "players": 2,
            "open": 2,
        });
        let listing = vec![4u8, 0, 0, 0, 1, 2, 3, 4];
        let listings = Arc::new(Listings { listing: listing.clone(), fetched: Mutex::new(Vec::new()) });
        let m = r.manager(vec![], Opts { room: Some(shared(room)), listings: Some(listings.clone()), ..with_iso(vec![rex_of(&r, &iso)], Value::Null) });
        // The question first (DolphinTool is not there: a card that differs by an unknown size).
        let answer = serde_json::to_value(m.mods.join(join_opts("rex", "BKSD", "u")).await.unwrap()).unwrap();
        assert_match(&answer, json!({ "outcome": "sd-card" }));
        assert!(m.launches().is_empty());
        // Yes: Dolphin gets the same listing, not fetched again.
        m.mods.join(ModsJoinOptions { sd_sync: Some(ModsSdChoice::Yes), ..join_opts("rex", "BKSD", "u") }).await.unwrap();
        assert_eq!(*listings.fetched.lock().unwrap(), [root]);
        let arg = m.launches()[0].clone();
        assert_match(&arg, json!({ "join": "BKSD", "sd_sync": "yes" }));
        assert_eq!(s(&arg, "sd_listing"), node_path::join(&[&r.user(), "Online", "room-sd-listing.bin"]));
        assert_eq!(std::fs::read(s(&arg, "sd_listing")).unwrap(), listing);
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn leaves_the_listing_out_when_the_room_plays_the_games_own_card() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let pplus = s(&m.refreshed().await[0], "id");
        m.mods.join(ModsJoinOptions { sd_sync: Some(ModsSdChoice::Yes), ..join_opts(&pplus, "BKSD", "u") }).await.unwrap();
        let launches = m.launches();
        assert_eq!(launches.len(), 1);
        assert!(!has(&launches[0], "sd_listing"));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn boots_a_game_of_the_list_that_is_only_an_sd_card_with_its_codes_in_its_hash() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let sd_path = r.p(&["netplay", "games", "universe", "sd.raw"]);
        write(&sd_path, "card");
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let mut universe = game("universe", "Universe", "3.0", None, &sd_path);
        universe.card_codes = Some(ppo_dolphin_games::types::CardCodeset { gct: "/codes/RSBE01.gct".into(), config: Some("/gameconfig.txt".into()) });
        m.mods.set_catalog_games(vec![universe], None).await;
        assert_match(
            &catalog(&m, "universe"),
            json!({ "launcherPath": null, "sdPath": sd_path, "cardCodes": { "gct": "/codes/RSBE01.gct", "config": "/gameconfig.txt" } }),
        );
        wait_for(|| truthy(&catalog(&m, "universe")["parts"]), WAIT).await;
        let built = catalog(&m, "universe");
        assert_eq!(built["parts"]["codes"], "/codes/RSBE01.gct|/gameconfig.txt");
        let parts = parts_of(&built);
        assert_eq!(s(&built, "hash"), combine_build_hash(&parts));
        assert_ne!(s(&built, "hash"), combine_build_hash(&ModBuildParts { codes: Some(None), ..parts }));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn are_games_of_the_list_on_the_settings_disc_follow_a_new_release_and_leave_when_deleted() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let folder = r.p(&["netplay", "games", "rex"]);
        let launcher_path = node_path::join(&[&folder, "launcher", "REX Launcher.elf"]);
        let sd_path = node_path::join(&[&folder, "sd.raw"]);
        write(&launcher_path, "elf");
        write(&sd_path, "card of release 1");
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let rex = |release: &str| game("rex", "REX", release, Some(&launcher_path), &sd_path);
        m.mods.set_catalog_games(vec![rex("1")], None).await;
        assert_match(
            &catalog(&m, "rex"),
            json!({ "name": "REX 1", "builtIn": true, "catalogRelease": "1", "discPath": iso, "launcherPath": launcher_path, "sdPath": sd_path }),
        );
        // Brawl Online's own Project+ and Brawl are still themselves, before it.
        let kinds: Vec<String> = m
            .plain_builds()
            .iter()
            .map(|b| match b.get("catalogId").and_then(Value::as_str) {
                Some(id) => id.to_owned(),
                None => b.get("builtInGame").and_then(Value::as_str).filter(|g| !g.is_empty()).unwrap_or("pplus").to_owned(),
            })
            .collect();
        assert_eq!(kinds, ["pplus", "brawl", "rex"]);
        // Its files are the launcher's: it is not taken off the list by hand.
        assert!(m.mods.remove_build(&s(&catalog(&m, "rex"), "id")).await.unwrap_err().message.contains("built into"));
        let id = s(&catalog(&m, "rex"), "id");
        wait_for(|| truthy(&catalog(&m, "rex")["parts"]), WAIT).await;

        // A new release: the same game of the list, checked again.
        write(&sd_path, "card of release 2, longer");
        m.mods.set_catalog_games(vec![rex("2")], None).await;
        assert_match(&catalog(&m, "rex"), json!({ "id": id, "name": "REX 2", "catalogRelease": "2" }));
        wait_for(|| truthy(&catalog(&m, "rex")["parts"]), WAIT).await;

        // No Brawl disc: the catalog's games leave with the two built-in ones, and come back with it.
        m.set_iso(Value::Null);
        m.mods.refresh_built_in().await;
        ppo_common::assert_json_eq!(m.plain_builds(), Vec::<Value>::new());
        m.set_iso(json!(iso));
        m.refreshed().await;
        assert_match(&catalog(&m, "rex"), json!({ "name": "REX 2" }));

        // Its folder deleted outside the launcher: still on the list, missing, until it is downloaded again.
        let back = s(&catalog(&m, "rex"), "id");
        m.mods.set_catalog_games(vec![], None).await;
        assert_match(&catalog(&m, "rex"), json!({ "id": back, "missing": true }));
        m.mods.set_catalog_games(vec![InstalledGame { missing: Some(true), ..rex("2") }], None).await;
        assert_match(&catalog(&m, "rex"), json!({ "id": back, "missing": true }));
        m.mods.set_catalog_games(vec![rex("2")], None).await;
        assert!(!has(&catalog(&m, "rex"), "missing"));
        wait_for(|| truthy(&catalog(&m, "rex")["parts"]), WAIT).await;
        // A download that did not finish: no game to play.
        m.mods.set_catalog_games(vec![InstalledGame { partial: Some(true), ..rex("3") }], None).await;
        assert!(!m.plain_builds().iter().any(|b| truthy(&b["catalogId"])));
        m.mods.set_catalog_games(vec![rex("2")], None).await;

        // Delete locally: off the list.
        m.mods.set_catalog_games(vec![], Some("rex".into())).await;
        assert!(!m.refreshed().await.iter().any(|b| truthy(&b["catalogId"])));
        assert_eq!(m.builds().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_their_save_from_the_catalogs_once_over_a_save_their_rooms_made_before_it_items_on() {
        // Sarah's board, 2026-12-03: the built-in Brawl mods did not start from their default save on first boot, so
        // items were on.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let folder = r.p(&["netplay", "games", "rex"]);
        let launcher_path = node_path::join(&[&folder, "launcher", "REX Launcher.elf"]);
        let sd_path = node_path::join(&[&folder, "sd.raw"]);
        let save_dir = node_path::join(&[&folder, "save", "data"]);
        write(&launcher_path, "elf");
        write(&sd_path, "card");
        write(&node_path::join(&[&save_dir, "autosv0.bin"]), "items off");
        write(&node_path::join(&[&save_dir, "banner.bin"]), "banner");
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        m.mods.set_catalog_games(vec![InstalledGame { save_dir: Some(save_dir.clone()), ..game("rex", "REX", "1", Some(&launcher_path), &sd_path) }], None).await;
        wait_for(|| truthy(&catalog(&m, "rex")["hash"]), WAIT).await;
        let user = r.user();
        let hash = s(&catalog(&m, "rex"), "hash");
        let id = s(&catalog(&m, "rex"), "id");
        let data = title_data_dir(&save_store_dir(&user, &hash), "0001000052534245").unwrap();
        // A launcher from before saves: its rooms made the game's own save.
        write(&node_path::join(&[&data, "autosv0.bin"]), "items on");
        m.mods.play_offline(&id).await.unwrap();
        m.close_all().await;
        assert_eq!(read(&node_path::join(&[&data, "autosv0.bin"])), "items off");
        assert_eq!(read(&node_path::join(&[&data, "banner.bin"])), "banner");
        let backups = node_path::join(&[&user, "SaveBackups", &hash[..16]]);
        let backup = names_or_none(&backups)[0].clone();
        assert_eq!(read(&node_path::join(&[&backups, &backup, "data", "autosv0.bin"])), "items on");
        // What the game writes from then on is the player's: never replaced again.
        write(&node_path::join(&[&data, "autosv0.bin"]), "the player's rules");
        m.mods.play_offline(&id).await.unwrap();
        m.close_all().await;
        assert_eq!(read(&node_path::join(&[&data, "autosv0.bin"])), "the player's rules");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keep_the_save_of_the_players_own_copy_of_a_catalog_game_and_give_one_only_when_it_has_none() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let folder = r.p(&["my REX"]);
        let save_dir = r.p(&["netplay", "games", "rex", "save", "data"]);
        let launcher_path = node_path::join(&[&folder, "REX Launcher.elf"]);
        let sd_path = node_path::join(&[&folder, "sd.raw"]);
        write(&launcher_path, "elf");
        write(&sd_path, "card");
        write(&node_path::join(&[&save_dir, "autosv0.bin"]), "items off");
        let m = r.manager(vec![], with_iso(vec![], json!(iso)));
        let own = InstalledGame { save_dir: Some(save_dir.clone()), own: Some(true), ..game("rex", "REX", "1", Some(&launcher_path), &sd_path) };
        m.mods.set_catalog_games(vec![own], None).await;
        wait_for(|| truthy(&catalog(&m, "rex")["hash"]), WAIT).await;
        let data = title_data_dir(&save_store_dir(&r.user(), &s(&catalog(&m, "rex"), "hash")), "0001000052534245").unwrap();
        write(&node_path::join(&[&data, "autosv0.bin"]), "from their own Dolphin");
        m.mods.play_offline(&s(&catalog(&m, "rex"), "id")).await.unwrap();
        m.close_all().await;
        assert_eq!(read(&node_path::join(&[&data, "autosv0.bin"])), "from their own Dolphin");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_their_lobbies_from_the_hosts_save_sent_to_the_starters_without_collect_vff() {
        // Bug report #461 (TREV#867): "Still forced to toggle items off every time I boot up a room". A lobby's game
        // started with no save, so with Brawl's own rules (items on). Since 2026-12-04 the host's save
        // goes out on room start, with no warning, without collect.vff (Stage Builder stages).
        let r = Rig::new();
        let iso = install_pplus(&r);
        let folder = r.p(&["netplay", "games", "rex"]);
        let launcher_path = node_path::join(&[&folder, "launcher", "REX Launcher.elf"]);
        let sd_path = node_path::join(&[&folder, "sd.raw"]);
        let save_dir = node_path::join(&[&folder, "save", "data"]);
        write(&launcher_path, "elf");
        write(&sd_path, "card");
        write(&node_path::join(&[&save_dir, "autosv0.bin"]), "items off");
        write(&node_path::join(&[&save_dir, COLLECT_VFF]), "the makers' stages");
        let vff = r.p(&["empty.vff"]);
        write(&vff, "empty collect.vff");
        let server = SaveServer::default();
        let room = shared(json!({ "code": "LBBY", "build": { "hash": "", "name": "REX" }, "hostName": "ANGE", "players": 1, "open": 4 }));
        let vff_path = vff.clone();
        let collect_vff: CollectVffFn = Arc::new(move |_| {
            let vff = vff_path.clone();
            async move { Ok(Some(vff)) }.boxed()
        });
        let m = r.manager(vec![], Opts { room: Some(room.clone()), saves: Some((Arc::new(server.clone()), collect_vff)), ..with_iso(vec![], json!(iso)) });
        m.mods.set_catalog_games(vec![InstalledGame { save_dir: Some(save_dir.clone()), ..game("rex", "REX", "1", Some(&launcher_path), &sd_path) }], None).await;
        wait_for(|| truthy(&catalog(&m, "rex")["parts"]), WAIT).await;
        let rex_id = s(&catalog(&m, "rex"), "id");
        let read_in = |dir: &str, name: &str| read(&node_path::join(&[dir, name]));

        // The first room: the host's store starts from the makers' save.
        m.mods.host(host_opts(&rex_id, Some("host"), None)).await.unwrap();
        let arg = m.launches()[0].clone();
        let key = s(&arg["build"], "save");
        assert_match(&arg, json!({ "lobby": true, "start_save": ANY_STRING }));
        let names: Vec<String> = unpack_room_save(&server.get(&key).unwrap(), &key).unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["autosv0.bin"]);
        assert_eq!(read_in(&s(&arg, "start_save"), "autosv0.bin"), "items off");
        assert_eq!(read_in(&s(&arg, "start_save"), COLLECT_VFF), "empty collect.vff");
        m.close_all().await;

        // What the host's game wrote since (name tags, rules) goes with its next room; its stages stay home.
        let data = title_data_dir(&save_store_dir(&r.user(), &s(&catalog(&m, "rex"), "hash")), "0001000052534245").unwrap();
        write(&node_path::join(&[&data, "autosv0.bin"]), "the host's tags and rules");
        write(&node_path::join(&[&data, COLLECT_VFF]), "the host's own stages");
        m.mods.host(host_opts(&rex_id, Some("host"), None)).await.unwrap();
        let next = m.launches()[1].clone();
        assert_ne!(s(&next["build"], "save"), key);
        assert_eq!(read_in(&s(&next, "start_save"), "autosv0.bin"), "the host's tags and rules");
        assert_eq!(read_in(&s(&next, "start_save"), COLLECT_VFF), "empty collect.vff");
        m.close_all().await;

        // A starter boots from the host's save, from the server, with the same empty collect.vff.
        {
            let mut room = room.lock().unwrap();
            room["build"] = next["build"].clone();
            room["started"] = json!(false);
        }
        assert_eq!(m.mods.join(join_opts(&rex_id, "LBBY", "starter")).await.unwrap(), ModsJoinResult::Joining);
        let joined = m.launches()[2].clone();
        assert_match(&joined, json!({ "join": "LBBY", "starter": true, "start_save": ANY_STRING }));
        assert_eq!(read_in(&s(&joined, "start_save"), "autosv0.bin"), "the host's tags and rules");
        assert_eq!(read_in(&s(&joined, "start_save"), COLLECT_VFF), "empty collect.vff");
        m.close_all().await;

        // A save the server does not have: asked, then the host's game after the start.
        room.lock().unwrap()["build"]["save"] = json!("0".repeat(64));
        let answer = serde_json::to_value(m.mods.join(join_opts(&rex_id, "LBBY", "starter")).await.unwrap()).unwrap();
        assert_match(&answer, json!({ "outcome": "warning" }));
        assert_eq!(m.launches().len(), 3);

        // A room without one (an older host): the game starts with no save, as the host's.
        room.lock().unwrap()["build"].as_object_mut().unwrap().shift_remove("save");
        assert_eq!(m.mods.join(join_opts(&rex_id, "LBBY", "starter")).await.unwrap(), ModsJoinResult::Joining);
        let fourth = m.launches()[3].clone();
        assert_match(&fourth, json!({ "starter": true }));
        assert!(!has(&fourth, "start_save"));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_mods_rooms_and_play_offline_play_its_one_subspace_save() {
        // Board card: Subspace played in a private room was not in Play offline.
        let r = Rig::new();
        let iso = install_pplus(&r);
        let subspace = |name: &str| crate::subspace_saves::save(&[name]);
        let main = node_path::join(&[&r.user(), "Wii", "title", "00010000", "52534245", "data"]);
        let template = node_path::join(&[&r.user(), "NetplaySave", "title", "00010000", "52534245", "data"]);
        let write_subspace = |dir: &str, name: &str| {
            for file in ppo_dolphin_mods::subspace_saves::SUBSPACE_FILES {
                std::fs::create_dir_all(dir).unwrap();
                std::fs::write(node_path::join(&[dir, file]), subspace(name)).unwrap();
            }
        };
        write_subspace(&main, "OFFLINE");
        write_subspace(&template, "TABOO");
        write(&node_path::join(&[&main, "autosv0.bin"]), "my tags");
        write(&node_path::join(&[&template, "autosv0.bin"]), "P+'s rules");
        let vff = r.p(&["empty.vff"]);
        write(&vff, "empty collect.vff");
        let collect_vff: CollectVffFn = Arc::new(move |_| {
            let vff = vff.clone();
            async move { Ok(Some(vff)) }.boxed()
        });
        let m = r.manager(vec![], Opts { saves: Some((Arc::new(SaveServer::default()), collect_vff)), ..with_iso(vec![], json!(iso)) });
        m.mods.refresh_built_in().await;
        let pplus = || m.mods.typed_builds().into_iter().find(|b| b.built_in == Some(true) && b.built_in_game.is_none()).expect("P+ in the list");
        wait_for(|| pplus().hash.is_some(), WAIT).await;
        let id = pplus().id;
        let read_in = |dir: &str, name: &str| std::fs::read(node_path::join(&[dir, name])).unwrap();

        // The store has no save: P+'s own, its rules, with the player's Subspace save.
        m.mods.host(host_opts(&id, Some("host"), None)).await.unwrap();
        let start = s(&m.launches()[0], "start_save");
        assert_eq!(read_in(&start, "autosv0.bin"), b"P+'s rules");
        assert_eq!(read_in(&start, "advsv0.bin"), subspace("OFFLINE"));
        m.close_all().await;

        // What the room wrote is the save Home plays next, and the next room's.
        let store = save_store_dir(&r.user(), &pplus().hash.unwrap());
        let data = title_data_dir(&store, "0001000052534245").unwrap();
        write(&node_path::join(&[&data, "autosv0.bin"]), "the room's tags");
        write_subspace(&data, "HOSTED");
        let stores = ppo_dolphin_mods::subspace_saves::subspace_stores(&m.mods.typed_builds(), "pplus", &r.user());
        assert_eq!(stores, [store]);
        ppo_dolphin_mods::subspace_saves::subspace_before_main_sync(&r.user(), &node_path::join(&[&r.user(), "Wii"]), "pplus", &stores, &|_| {}).unwrap();
        assert_eq!(read_in(&main, "advsv0.bin"), subspace("HOSTED"));
        assert_eq!(read_in(&main, "autosv0.bin"), b"my tags");
        write_subspace(&main, "OFFLINE 2");
        m.mods.host(host_opts(&id, Some("host"), None)).await.unwrap();
        let next = m.launches()[1].clone();
        assert_match(&next, json!({ "start_save_is_store": true }));
        assert_eq!(read_in(&s(&next, "start_save"), "advsv0.bin"), subspace("OFFLINE 2"));
        assert_eq!(read_in(&s(&next, "start_save"), "autosv0.bin"), b"the room's tags");
        assert_eq!(read_in(&data, "advsv1.bin"), subspace("OFFLINE 2"));
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn makes_a_game_the_player_added_that_is_a_catalog_game_file_for_file_that_game_its_codes_kept() {
        let r = Rig::new();
        let iso = install_pplus(&r);
        let folder = r.p(&["my REX"]);
        let launcher_path = node_path::join(&[&folder, "REX Launcher.elf"]);
        let sd_path = node_path::join(&[&folder, "sd.raw"]);
        write(&launcher_path, "elf");
        write(&sd_path, "card of release 1");
        let on = json!([{ "name": "Mine", "kind": "gecko", "lines": ["04000000 00000001"], "source": "yours" }]);
        let mine = r
            .old_build("mine", json!({ "name": "My REX", "discPath": iso, "launcherPath": launcher_path, "sdPath": sd_path, "codes": { "on": on, "yours": [] } }))
            .await;
        let m = r.manager(vec![], with_iso(vec![mine], json!(iso)));
        m.refreshed().await;
        m.mods.hash_build("mine").await.unwrap();
        let parts = parts_of(&m.find(|b| b["id"] == "mine").unwrap());
        let card_root = parts.sd_card.clone().flatten().unwrap();
        let launcher = parts.launcher.clone().unwrap();
        // What the games manager asks: its card and launcher the catalog's, its files as they were checked.
        assert_eq!(
            m.mods.own_copy_of(Some(&card_root), Some(&launcher)).await.unwrap(),
            Some(OwnCopy { launcher_path: Some(launcher_path.clone()), sd_path: sd_path.clone() })
        );
        assert_eq!(m.mods.own_copy_of(Some(&"0".repeat(64)), Some(&launcher)).await.unwrap(), None);

        // The games manager took it: one game, the catalog's, with the player's id, codes and files.
        m.mods.set_catalog_games(vec![InstalledGame { own: Some(true), ..game("rex", "REX", "1", Some(&launcher_path), &sd_path) }], None).await;
        let rex: Vec<Value> = m.plain_builds().into_iter().filter(|b| b["catalogId"] == "rex").collect();
        assert_eq!(rex.len(), 1);
        assert_match(
            &rex[0],
            json!({ "id": "mine", "name": "REX 1", "builtIn": true, "launcherPath": launcher_path, "sdPath": sd_path, "codes": { "on": on } }),
        );
        assert!(!m.plain_builds().iter().any(|b| b["id"] == "mine" && !truthy(&b["catalogId"])));

        // Written to since (played offline): not the catalog's card any more.
        write(&sd_path, "card of release 1, with the player's settings");
        assert_eq!(m.mods.own_copy_of(Some(&card_root), Some(&launcher)).await.unwrap(), None);
    }
}

mod room_codes {
    use super::*;

    /// A game ini in a Dolphin User folder's GameSettings.
    fn game_ini(user: &str, name: &str, lines: &[&str]) {
        write(&node_path::join(&[user, "GameSettings", &format!("{name}.ini")]), lines.join("\r\n"));
    }

    fn own(r: &Rig) -> String {
        r.p(&["own Dolphin"])
    }

    async fn mario_party(r: &Rig, over: Value) -> Value {
        r.old_build("mp6", with(&json!({ "gameId": "GP6E01", "revision": 0, "platform": "gamecube" }), over)).await
    }

    fn codes_of(v: &Value) -> ModBuildCodes {
        serde_json::from_value(ppo_ipc::js::plain(v.clone())).unwrap()
    }

    fn sources(build: &Value) -> Vec<String> {
        build["codes"]["on"].as_array().unwrap().iter().map(|c| s(c, "source")).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_with_the_codes_on_in_the_players_dolphins_and_its_room_runs_them() {
        let r = Rig::new();
        game_ini(
            &own(&r),
            "GP6E01",
            &["[Gecko]", "$Faster Boot Time [gamemasterplc]", "204cdc74 386003e8", "*Skips the intro", "$Off", "04001238 00000002", "[Gecko_Enabled]", "$Faster Boot Time"],
        );
        // Brawl Online's own Dolphin, by the 3-letter name; and a code of Dolphin's list turned on there.
        game_ini(
            &r.user(),
            "GP6",
            &["[ActionReplay]", "$Marker", "04002F04 CAFEBABE", "[ActionReplay_Enabled]", "$Marker", "[Gecko_Enabled]", "$QOL - Instant Text Display"],
        );
        let m = r.manager(vec![mario_party(&r, json!({})).await], Opts::default());
        m.mods.host(host_opts("mp6", None, None)).await.unwrap();
        let codes = room_codes(&m.launches()[0]);
        assert_eq!(codes.len(), 3);
        assert_eq!(codes[0], RoomCode { name: "Marker".into(), kind: ModCodeKind::Ar, lines: vec!["04002F04 CAFEBABE".into()] });
        assert_eq!(codes[1], RoomCode { name: "Faster Boot Time".into(), kind: ModCodeKind::Gecko, lines: vec!["204CDC74 386003E8".into()] });
        assert_eq!(codes[2].name, "QOL - Instant Text Display");
        assert_eq!(codes[2].kind, ModCodeKind::Gecko);
        assert_eq!(codes[2].lines.len(), 1);
        let line = &codes[2].lines[0];
        assert!(
            line.len() == 17 && line.char_indices().all(|(i, c)| if i == 8 { c == ' ' } else { c.is_ascii_digit() || ('A'..='F').contains(&c) }),
            "{line}"
        );
        // Kept with the game: the player's Dolphin changing later changes nothing.
        assert_eq!(sources(&m.plain_builds()[0]), ["own", "own", "dolphin"]);
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_a_brawl_game_with_the_recommended_ones_only_its_inis_are_an_old_p_plus_netplay_setups() {
        let r = Rig::new();
        game_ini(&own(&r), "RSBE01", &["[Gecko]", "+$Netplay Code", "04001234 00000001"]);
        let m = r.manager(vec![r.old_build("rex", json!({})).await], Opts::default());
        m.mods.host(host_opts("rex", None, None)).await.unwrap();
        let build = m.plain_builds()[0].clone();
        let on = build["codes"]["on"].as_array().unwrap().clone();
        assert!(!on.is_empty());
        assert!(sources(&build).iter().all(|s| s == "recommended"));
        let names: Vec<String> = room_codes(&m.launches()[0]).into_iter().map(|c| c.name).collect();
        assert_eq!(names, on.iter().map(|c| s(c, "name")).collect::<Vec<_>>());
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn runs_none_for_a_mod_booted_by_its_launcher_its_own_gecko_code_handler_is_where_dolphins_goes() {
        let r = Rig::new();
        let launcher_path = r.p(&["minus.dol"]);
        write(&launcher_path, "launcher");
        let on = json!([{ "name": "Old", "kind": "gecko", "lines": ["04000000 00000001"], "source": "yours" }]);
        let m = r.manager(vec![r.old_build("minus", json!({ "launcherPath": launcher_path, "codes": { "on": on, "yours": [] } })).await], Opts::default());
        m.mods.host(host_opts("minus", None, None)).await.unwrap();
        assert!(!has(&m.launches()[0], "codes"));
        m.close_all().await;
        let err = m.mods.set_codes("minus", codes_of(&json!({ "on": on, "yours": [] }))).await.unwrap_err();
        assert!(err.message.contains("its own codes"), "{err}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lists_the_players_dolphins_dolphins_own_and_the_databases() {
        let r = Rig::new();
        game_ini(&own(&r), "GP6E01", &["[Gecko]", "$Mine", "04000004 00000001"]);
        let database = ["GP6E01", "Mario Party 6", "", "Moon Jump [someone]", "28000000 00000000", "Hold A", "", "Bad [x]", "2834XXXX YYYYZZZZ", ""].join("\r\n");
        let code_database: CodeDatabaseFn = Arc::new(move |id| {
            let answer = if id == "GP6E01" { Some(database.clone()) } else { None };
            async move { Ok(answer) }.boxed()
        });
        let m = r.manager(vec![mario_party(&r, json!({})).await], Opts { code_database: Some(code_database), ..Opts::default() });
        let CodeListsAnswer { codes, lists } = m.mods.code_lists("mp6").await.unwrap();
        ppo_common::assert_json_eq!(ppo_ipc::js::plain(codes), json!({ "on": [], "yours": [], "changed": false }));
        assert_eq!(lists.own.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
        assert_eq!(lists.own_files, [node_path::join(&[&own(&r), "GameSettings", "GP6E01.ini"])]);
        // Dolphin's list for Mario Party 6 (dolphin_codes.json).
        assert!(lists.dolphin.len() > 50);
        let notes = lists.dolphin.iter().find(|c| c.name == "QOL - Auto Advance Text Boxes").and_then(|c| c.notes.clone()).unwrap();
        assert!(notes.contains("without pushing A"));
        assert_eq!(
            m.mods.database_codes("mp6").await.unwrap(),
            [
                ModCode { name: "Moon Jump".into(), kind: ModCodeKind::Gecko, lines: vec!["28000000 00000000".into()], author: Some("someone".into()), notes: Some("Hold A".into()) },
                ModCode { name: "Bad".into(), kind: ModCodeKind::Gecko, lines: vec!["2834XXXX YYYYZZZZ".into()], author: Some("x".into()), notes: None },
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_tatsunoko_vs_capcom_with_the_recommended_codes_until_the_player_changes_them() {
        let r = Rig::new();
        let tvc = r.old_build("tvc", json!({ "gameId": "STKE08", "revision": 0, "platform": "wii" })).await;
        let older = with(&tvc, json!({ "id": "older", "codes": { "on": [], "yours": [] } }));
        let m = r.manager(vec![tvc, older], Opts::default());
        m.mods.seed_codes().await;
        for build in m.plain_builds() {
            assert_eq!(sources(&build), ["recommended", "recommended"]);
            assert_match(&build["codes"], json!({ "changed": false, "recommended": ANY_STRING }));
        }
        let CodeListsAnswer { codes, lists } = m.mods.code_lists("tvc").await.unwrap();
        let codes = codes_of(&codes);
        assert_eq!(lists.recommended.iter().map(|c| c.name.clone()).collect::<Vec<_>>(), codes.on.iter().map(|c| c.name.clone()).collect::<Vec<_>>());
        // Kept as it was: not a change.
        assert_eq!(m.mods.set_codes("tvc", codes.clone()).await.unwrap()["changed"], false);
        let kept = m.mods.set_codes("tvc", ModBuildCodes { on: codes.on[1..].to_vec(), ..codes.clone() }).await.unwrap();
        assert_match(&kept, json!({ "changed": true, "recommended": codes.recommended }));
        m.mods.host(host_opts("tvc", None, None)).await.unwrap();
        assert_eq!(room_codes(&m.launches()[0]), [RoomCode { name: codes.on[1].name.clone(), kind: ModCodeKind::Gecko, lines: codes.on[1].lines.clone() }]);
        m.close_all().await;
    }

    // docs/design/tournaments.md §19.5: a tournament set's Other Games room.

    #[tokio::test(flavor = "multi_thread")]
    async fn hosts_a_tournament_sets_room_under_the_sets_key_private_with_the_events_codes_and_not_the_games() {
        let r = Rig::new();
        let mine = json!([{ "name": "Mine", "kind": "gecko", "lines": ["0426B6A0 0000001E"], "source": "yours" }]);
        let m = r.manager(vec![mario_party(&r, json!({ "codes": { "on": mine, "yours": mine, "changed": true } })).await], Opts::default());
        let codes = json!([{ "name": "Unlock everything", "kind": "gecko", "lines": ["e0000000  80008000"] }]);
        let set = |key: &str, codes: Value| ModsHostOptions {
            tournament: Some(ModsHostSet { key: key.into(), codes }),
            ..host_opts("mp6", None, None)
        };
        m.mods.host(set("ABCDEF/1/12", codes.clone())).await.unwrap();
        let arg = m.launches()[0].clone();
        assert_eq!((arg["tournament"].clone(), arg["public"].clone()), (json!("ABCDEF/1/12"), json!(false)));
        // The event's, as Dolphin takes a line; the game's own code is not run.
        assert_eq!(room_codes(&arg), [RoomCode { name: "Unlock everything".into(), kind: ModCodeKind::Gecko, lines: vec!["E0000000 80008000".into()] }]);
        assert_eq!(m.state()["tournament"], json!("ABCDEF/1/12"));
        m.close_all().await;
        // An ordinary room after it is nobody's set.
        m.mods.host(host_opts("mp6", None, None)).await.unwrap();
        assert!(!has(&m.launches()[1], "tournament"));
        assert_eq!(m.state()["tournament"], Value::Null);
        m.close_all().await;
        // What is not a set's key, or not a code Dolphin runs, starts nothing.
        let err = m.mods.host(set("../etc", json!([]))).await.unwrap_err();
        assert!(err.message.contains("not a tournament set"), "{err}");
        let bad = json!([{ "name": "Bad", "kind": "gecko", "lines": ["2834XXXX YYYYZZZZ"] }]);
        let err = m.mods.host(set("ABCDEF/1/12", bad)).await.unwrap_err();
        assert!(err.message.contains("cannot be read"), "{err}");
        assert_eq!(m.launches().len(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn opens_a_sets_room_with_the_players_own_game_of_the_events_disc_and_says_when_they_have_none() {
        let r = Rig::new();
        let m = r.manager(vec![mario_party(&r, json!({})).await], Opts::default());
        let game = m.mods.event_game("mp6").await.unwrap();
        let codes = json!([{ "name": "Unlock everything", "kind": "gecko", "lines": ["E0000000 80008000"] }]);
        // Another player's copy of the game is the same disc with another name: theirs hosts it.
        let mut build = serde_json::to_value(&game.build).unwrap();
        build["name"] = json!("The TO's Mario Party");
        let event = json!({ "build": build, "codes": codes });
        assert_eq!(m.mods.host_set(None, "ABCDEF/2/3".into(), &event).await.unwrap(), ModsHostSetResult::Hosting);
        let arg = m.launches()[0].clone();
        assert_eq!((arg["tournament"].clone(), arg["public"].clone(), arg["codes"].clone()), (json!("ABCDEF/2/3"), json!(false), codes.clone()));
        m.close_all().await;
        let mut other = event.clone();
        other["build"]["hash"] = json!("ab".repeat(32));
        other["build"]["disc"] = json!("cd".repeat(20));
        assert!(matches!(m.mods.host_set(None, "ABCDEF/2/3".into(), &other).await.unwrap(), ModsHostSetResult::NoGame { .. }));
        assert_eq!(m.launches().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn names_a_game_for_an_event_as_its_rooms_do_with_the_codes_it_has_on() {
        let r = Rig::new();
        let mine = json!([{ "name": "Mine", "kind": "gecko", "lines": ["0426B6A0 0000001E"], "source": "yours" }]);
        let m = r.manager(vec![mario_party(&r, json!({ "codes": { "on": mine, "yours": mine, "changed": true } })).await], Opts::default());
        let game = m.mods.event_game("mp6").await.unwrap();
        let build = &m.plain_builds()[0];
        assert_eq!(game.build.name, s(build, "name"));
        assert_eq!(game.build.hash, s(build, "hash"));
        assert!(game.build.disc_label.as_deref().is_some_and(|l| l.starts_with("GP6E01")), "{:?}", game.build.disc_label);
        assert_eq!(game.build.sd.as_deref(), Some(""));
        assert_eq!(game.codes, [RoomCode { name: "Mine".into(), kind: ModCodeKind::Gecko, lines: vec!["0426B6A0 0000001E".into()] }]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_the_codes_checked_and_not_while_the_games_room_is_open() {
        let r = Rig::new();
        let m = r.manager(vec![mario_party(&r, json!({ "codes": { "on": [], "yours": [] } })).await], Opts::default());
        let mine = json!({ "name": "Turn count 30 \u{7}", "kind": "gecko", "lines": ["0426b6a0  0000001e"] });
        let kept = m
            .mods
            .set_codes(
                "mp6",
                codes_of(&json!({
                    "yours": [mine],
                    "on": [
                        with(&mine, json!({ "source": "yours" })),
                        // Lines to fill in: not run.
                        { "name": "Bad", "kind": "gecko", "lines": ["2834XXXX YYYYZZZZ"], "source": "database" },
                    ],
                })),
            )
            .await
            .unwrap();
        let clean = json!({ "name": "Turn count 30", "kind": "gecko", "lines": ["0426B6A0 0000001E"] });
        let kept = ppo_ipc::js::plain(kept);
        ppo_common::assert_json_eq!(kept, json!({ "on": [with(&clean, json!({ "source": "yours" }))], "yours": [clean], "changed": true }));
        ppo_common::assert_json_eq!(m.plain_builds()[0]["codes"], kept);
        m.mods.host(host_opts("mp6", None, None)).await.unwrap();
        ppo_common::assert_json_eq!(m.launches()[0]["codes"], json!([clean]));
        let empty = || ModBuildCodes::default();
        assert!(m.mods.set_codes("mp6", empty()).await.unwrap_err().message.contains("Leave the room"));
        m.close_all().await;
        m.mods.set_codes("mp6", empty()).await.unwrap();
    }
}

mod plays_search_room {
    use super::*;

    fn online(r: &Rig) -> String {
        r.p(&["netplay", "User", "Online"])
    }

    /// Dolphin's room file: this player hosts `code`, with players in `taken` and the slots in `closed` closed.
    fn room_status(code: &str, taken: &[i64], closed: &[i64], error: &str, hash: &str) -> Value {
        let slots: Vec<Value> = [1, 2, 3, 4]
            .iter()
            .map(|slot| {
                let mut v = json!({ "slot": slot, "open": !closed.contains(slot) });
                if taken.contains(slot) {
                    v["player"] = json!({ "name": format!("p{slot}") });
                }
                v
            })
            .collect();
        json!({
            "version": 1,
            "kind": "host",
            "state": "in",
            "error": error,
            "room": { "code": code, "public": true, "build": { "hash": hash, "name": "x" }, "host": 1, "you": 1, "slots": slots },
            "session": { "phase": "idle" },
            "lastRequest": null,
            "pid": 1,
            "updatedAt": ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap(),
        })
    }

    fn room_file(r: &Rig, code: &str, taken: &[i64], closed: &[i64], error: &str, hash: &str) {
        write_status(r, &room_status(code, taken, closed, error, hash));
    }

    fn write_status(r: &Rig, status: &Value) {
        write(&node_path::join(&[&online(r), "mods-room.json"]), status.to_string());
    }

    fn request(r: &Rig) -> Value {
        std::fs::read_to_string(node_path::join(&[&online(r), "mods-request.json"]))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!({}))
    }

    fn status_code(m: &M) -> Option<String> {
        m.state()["status"]["room"]["code"].as_str().map(str::to_owned)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn starts_its_lobby_once_a_second_player_is_in_it_docs_design_room_lobby_md() {
        let r = Rig::new();
        let m = r.manager(vec![r.old_build("mp6", json!({})).await], Opts::default());
        m.mods.host(host_opts("mp6", Some("u"), Some(true))).await.unwrap();
        let lobby = |players: &[i64], started: bool| {
            let mut status = room_status("BBBB", players, &[3, 4], "", "h");
            status["room"]["lobby"] = json!(true);
            status["room"]["started"] = json!(started);
            write_status(&r, &status);
        };
        lobby(&[1], false);
        wait_for(|| status_code(&m).as_deref() == Some("BBBB"), WAIT).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_ne!(request(&r)["op"], "start");
        lobby(&[1, 2], false);
        wait_for(|| request(&r)["op"] == "start", WAIT).await;
        m.close_all().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closes_its_slots_one_at_a_time_once_it_is_open_then_lets_the_host_open_them_again() {
        let r = Rig::new();
        let m = r.manager(vec![r.old_build("mp6", json!({})).await], Opts::default());
        m.mods.host(host_opts("mp6", None, Some(true))).await.unwrap();
        assert_eq!(m.state()["search"], true);
        room_file(&r, "AAAA", &[1], &[], "", "h");
        wait_for(|| matches(&request(&r), &json!({ "op": "slot", "slot": 3 })), WAIT).await;
        room_file(&r, "AAAA", &[1], &[3], "", "h");
        wait_for(|| matches(&request(&r), &json!({ "op": "slot", "slot": 4 })), WAIT).await;
        room_file(&r, "AAAA", &[1], &[3, 4], "", "h");
        wait_for(
            || {
                let slots = m.state()["status"]["room"]["slots"].as_array().cloned().unwrap_or_default();
                let closed: Vec<i64> = slots.iter().filter(|x| x["open"] == false).map(|x| x["slot"].as_i64().unwrap()).collect();
                closed == [3, 4]
            },
            WAIT,
        )
        .await;
        std::fs::remove_file(node_path::join(&[&online(&r), "mods-request.json"])).unwrap();
        // Done: a slot the host opens again stays open.
        room_file(&r, "AAAA", &[1], &[4], "", "h");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        ppo_common::assert_json_eq!(request(&r), json!({}));
        m.close_all().await;
        assert_eq!(m.state()["search"], false);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn is_not_a_search_room_when_the_room_was_created_or_joined() {
        let r = Rig::new();
        let m = r.manager(vec![r.old_build("mp6", json!({})).await], Opts::default());
        m.mods.host(host_opts("mp6", None, None)).await.unwrap();
        assert_eq!(m.state()["search"], false);
        m.close_all().await;
    }

    fn other_room() -> Value {
        json!({ "code": "AAAA", "build": { "hash": "", "name": "x" }, "hostName": "h", "players": 1, "open": 2, "started": false })
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
    async fn finds_another_searchs_room_of_its_game_in_the_public_rooms_by_itself_and_the_later_code_moves() {
        let r = Rig::new();
        let other = shared(other_room());
        let m = r.manager(vec![r.old_build("mp6", json!({})).await], Opts { room: Some(other.clone()), ..Opts::default() });
        let listed: Arc<Mutex<Vec<Value>>> = Arc::default();
        let reads = Arc::new(AtomicUsize::new(0));
        {
            let listed = listed.clone();
            let reads = reads.clone();
            m.mods.set_room_list(Arc::new(move |_uid| {
                reads.fetch_add(1, Ordering::SeqCst);
                let rooms = listed.lock().unwrap().clone();
                async move { Ok(rooms) }.boxed()
            }));
        }
        m.mods.host(host_opts("mp6", Some("u"), Some(true))).await.unwrap();
        let built = m.plain_builds()[0].clone();
        other.lock().unwrap()["build"] = json!({ "hash": built["hash"], "name": "x", "disc": built["parts"]["disc"], "sd": "" });
        let other_now = other.lock().unwrap().clone();
        let mine = with(&other_now, json!({ "code": "BBBB", "hostUid": "u" }));
        // A room of the player's own left behind (an earlier code), another search's of another game, and the other
        // search's room of this game.
        listed.lock().unwrap().extend([
            with(&mine, json!({ "code": "AAAA" })),
            with(&other_now, json!({ "code": "AAAB", "build": with(&other_now["build"], json!({ "sd": "c".repeat(64) })) })),
            mine.clone(),
        ]);
        room_file(&r, "BBBB", &[1], &[3, 4], "", &s(&built, "hash"));
        wait_for(|| reads.load(Ordering::SeqCst) >= 2, 12_000).await;
        assert_eq!(m.launches().len(), 1);
        *listed.lock().unwrap() = vec![other_now.clone(), mine];
        wait_for(|| request(&r)["op"] == "leave", 15_000).await;
        m.close_all().await;
        wait_for(|| m.launches().get(1).is_some_and(|l| l["join"] == "AAAA"), WAIT).await;
        m.close_all().await;
    }

    // One thread: a poll shows the room and then notes its slots are closed, with no await between. On several, a busy
    // machine ran the test in that gap, where the search still stays (no "leave" ever came).
    #[tokio::test]
    async fn moves_to_another_searchs_room_of_the_same_game_and_opens_its_own_again_when_that_join_fails() {
        let r = Rig::new();
        let other = shared(other_room());
        let m = r.manager(vec![r.old_build("mp6", json!({})).await], Opts { room: Some(other.clone()), ..Opts::default() });
        m.mods.host(host_opts("mp6", Some("u"), Some(true))).await.unwrap();
        let built = m.plain_builds()[0].clone();
        other.lock().unwrap()["build"] = json!({ "hash": built["hash"], "name": "x", "disc": built["parts"]["disc"], "sd": "" });
        let move_to = || MoveSearchOptions { build_id: "mp6".into(), code: "AAAA".into(), uid: "u".into() };
        // Still closing its own slots: it stays.
        m.mods.move_search(move_to()).await.unwrap();
        assert_eq!(m.launches().len(), 1);
        room_file(&r, "BBBB", &[1], &[3, 4], "", "h");
        wait_for(|| status_code(&m).as_deref() == Some("BBBB"), WAIT).await;
        // Not the same card: it stays.
        other.lock().unwrap()["build"]["sd"] = json!("c".repeat(64));
        m.mods.move_search(move_to()).await.unwrap();
        assert_eq!(m.launches().len(), 1);
        other.lock().unwrap()["build"]["sd"] = json!("");

        let mods = m.mods.clone();
        let moving = tokio::spawn(async move { mods.move_search(move_to()).await });
        wait_for(|| request(&r)["op"] == "leave", WAIT).await;
        m.close_all().await;
        moving.await.unwrap().unwrap();
        assert_match(&m.launches()[1], json!({ "join": "AAAA" }));
        // The room was gone by then: Dolphin closes with why, and the search's own room opens again.
        room_file(&r, "", &[], &[], "Room not found.", "h");
        m.close_all().await;
        wait_for(|| m.launches().len() == 3, WAIT).await;
        assert_match(&m.launches()[2], json!({ "host": true, "public": true }));
        assert_eq!(m.state()["search"], true);
        m.close_all().await;
    }
}
