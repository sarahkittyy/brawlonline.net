//! The Brawl Mods tab's state in the app (docs/design/brawl-mods.md §3, §4, §8): the
//! player's builds (settings `modBuilds`), their hashes, and the room our Dolphin runs.
//!
//! Its methods are in files by area: this one (the state, the
//! events, the small helpers, the code database), `builds.rs` (the built-in and catalog games, the
//! player's games, hashing), `rooms.rs` (rooms: join by code, host, join, lobbies, Play's search,
//! launching and closing), `codes_saves.rs` (codes and saves).
//!
//! Design (as `ppo-dolphin`'s manager):
//! - **One manager, a handle.** `ModsManager(Arc<Inner>)`: clones are the same manager.
//! - **One lock at a time.** The manager's fields are in `State`, behind one `std::sync::Mutex`, taken
//!   for one run of synchronous code between two waits and let go before any `.await` and any
//!   listener. A read of the builds and the write of the list made from it (with no wait between)
//!   is done under `builds_lock`, so two tasks never write over each other's list.
//! - **Builds are the JavaScript objects.** A build is the stored object (`Obj`, the bridge's form:
//!   an `undefined` value is its tag), changed as a spread changes an object (`{ ...b, x }` keeps the
//!   keys' places and adds new ones last; `delete` takes the key out), so settings.json and the page
//!   get the keys in the order they were stored in. `typed()` reads one as `types::ModBuild` for the
//!   functions of the other files.
//! - **Promises in fields.** `hashing`, `rehashing` and `builtInRefresh` are shared futures of tasks
//!   that run by themselves (`tokio::spawn`), as a promise runs whether or not anyone waits for it;
//!   work nobody waits for is a spawned task.
//! - **The Dolphin manager, the settings and the servers** are traits and closures
//!   (`ModsDolphin`, `ModsSettings`, `ModsManagerOptions`): see README.md.

mod builds;
mod codes_saves;
mod rooms;
mod tournament;

pub use builds::{auto_name, room_build, with_card_codes, ModBuildPatch, OwnCopy};
pub use codes_saves::CodeListsAnswer;
pub use rooms::MoveSearchOptions;
pub use tournament::{event_codes, is_set_key};

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures::future::{BoxFuture, FutureExt, Shared};
use indexmap::IndexMap;
use ppo_common::js;
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_dolphin_base::game_data::ByteProgress;
use ppo_dolphin_games::games::CatalogNewest;
use ppo_dolphin_games::types::InstalledGame;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::disc_info::DiscInfo;
use crate::mods_args::{ModsOfflineSaves, ModsRoomArg};
use crate::room_save::{NoRoomSaves, RoomSaveStore};
use crate::sd_hash::SdHashFn;
use crate::sd_listing::{NoListings, SdListingStore};
use crate::types::*;

pub(crate) const LOG: Scope = Scope::new("dolphin/mods");

/// A build as the manager holds it: the stored JavaScript object, in the bridge's form.
pub type Obj = Map<String, Value>;

/// The code database Dolphin's Download Codes reads (codes.rc24.xyz, geckocodes.org's mirror): a
/// game's codes, kept a week in the netplay User folder's cache.
pub const CODE_DATABASE_URL: &str = "https://codes.rc24.xyz/txt.php?txt=";
const CODE_DATABASE_KEEP_MS: f64 = 7.0 * 24.0 * 3600.0 * 1000.0;

/// How often the room file is read while Dolphin runs a room.
const POLL_MS: u64 = 500;
/// A search's slot asked closed is asked again after this long when the room still shows it open.
const SEARCH_SLOT_RETRY_MS: f64 = 2000.0;
/// How long a search's room has to close when it moves to another search's room.
const SEARCH_LEAVE_MS: u64 = 15_000;
/// A move whose join fails this soon opens the player's search room again.
const SEARCH_MOVE_BACK_MS: f64 = 60_000.0;
/// How often a search waiting alone reads the public rooms for another search's room of its game.
const SEARCH_LIST_MS: f64 = 4000.0;
/// How long another search's room has to stay listed before this search's room moves to it (not a room the list
/// still shows after it closed).
const SEARCH_MOVE_AFTER_MS: f64 = 3000.0;
const MAX_BUILD_NAME: i64 = 64;
/// How long a room card's listing fetched for the SD card question is kept for the join its answer
/// starts (the player reads the question first).
const LISTING_KEEP_MS: f64 = 10.0 * 60_000.0;

/// In a build's save store (`<User>/Saves/<16 hex>/`, beside its `title` folder) once it has started from its catalog
/// game's save (`seedCatalogSave`): the game's id. Dolphin copies only the title's save out of a store.
pub const CATALOG_SAVE_MARK: &str = ".catalog-save";

/// An error of the manager, as `String(err)` shows it (`name: message`)
/// and as the page gets it (`message`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModsError {
    pub name: String,
    pub message: String,
}

impl ModsError {
    /// `new Error(message)`.
    pub fn new(message: impl Into<String>) -> Self {
        ModsError { name: "Error".into(), message: message.into() }
    }

    pub fn named(name: impl Into<String>, message: impl Into<String>) -> Self {
        ModsError { name: name.into(), message: message.into() }
    }
}

impl std::fmt::Display for ModsError {
    /// `String(err)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.message.is_empty() {
            f.write_str(&self.name)
        } else {
            write!(f, "{}: {}", self.name, self.message)
        }
    }
}

impl From<NodeError> for ModsError {
    fn from(err: NodeError) -> Self {
        ModsError::new(err.message)
    }
}

impl From<crate::room_save::RoomSaveFailure> for ModsError {
    fn from(err: crate::room_save::RoomSaveFailure) -> Self {
        ModsError::new(err.message())
    }
}

impl From<ppo_brawl_assets::js::Error> for ModsError {
    fn from(err: ppo_brawl_assets::js::Error) -> Self {
        // (FatError sets no name of its own: it is an "Error", as a file system error is.)
        let name = match err.kind {
            ppo_brawl_assets::js::ErrorKind::Range => "RangeError",
            _ => "Error",
        };
        ModsError::named(name, err.message)
    }
}

impl From<ModsError> for ppo_ipc::IpcError {
    fn from(err: ModsError) -> Self {
        if err.name == "Error" {
            ppo_ipc::IpcError::new(err.message)
        } else {
            ppo_ipc::IpcError::named(err.name, err.message)
        }
    }
}

pub type ModsResult<T> = Result<T, ModsError>;

/// What the manager reads and changes of the settings (`SettingsManager`'s `get` and `updateSetting`).
pub trait ModsSettings: Send + Sync {
    /// `settings.get()`, in the bridge's form (an `undefined` value is its tag).
    fn get(&self) -> Value;
    /// `settings.updateSetting(key, value)`: the change counts at once (the next `get` has it); the
    /// future is its save.
    fn update_setting(&self, key: &str, value: Value) -> BoxFuture<'static, ModsResult<()>>;
}

impl ModsSettings for ppo_settings::SettingsManager {
    fn get(&self) -> Value {
        self.get_value()
    }

    fn update_setting(&self, key: &str, value: Value) -> BoxFuture<'static, ModsResult<()>> {
        let saved = ppo_settings::SettingsManager::update_setting(self, key, value);
        async move { saved.await.map_err(|err| ModsError::new(err.to_string())) }.boxed()
    }
}

/// What a closed Dolphin calls (`launchModsDolphin`'s `onClose`).
pub type OnClose = Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>;

/// What the manager calls of the Dolphin manager (`DolphinManager`), each method with the call it
/// stands for.
pub trait ModsDolphin: Send + Sync {
    /// `dolphin.netplayUserFolder()`
    fn netplay_user_folder(&self) -> String;
    /// `dolphin.netplayOnlineDir()`
    fn netplay_online_dir(&self) -> String;
    /// The netplay Dolphin's NAND: its User folder's `Wii`, or the one its settings name.
    fn netplay_nand_root(&self) -> BoxFuture<'static, String> {
        let nand = ppo_common::node_path::join(&[&self.netplay_user_folder(), "Wii"]);
        async move { nand }.boxed()
    }
    /// `dolphin.isNetplayRunning()`
    fn is_netplay_running(&self) -> bool;
    /// `await dolphin.closeNetplayForOtherGame()`
    fn close_netplay_for_other_game(&self) -> BoxFuture<'static, ModsResult<bool>>;
    /// `dolphin.netplayOpenMessage()`
    fn netplay_open_message(&self) -> String;
    /// `await dolphin.configureDolphin(DolphinLaunchType.NETPLAY, { extraArgs, onClose })`
    fn configure_netplay_dolphin(&self, extra_args: Vec<String>, on_close: Arc<dyn Fn() + Send + Sync>) -> BoxFuture<'static, ModsResult<()>>;
    /// `await dolphin.launchModsDolphin(build, room, onClose, offline)`: `build` is the object as the
    /// manager has it.
    fn launch_mods_dolphin(&self, build: Value, room: Option<ModsRoomArg>, on_close: OnClose, offline: Option<ModsOfflineSaves>) -> BoxFuture<'static, ModsResult<()>>;
    /// `dolphin.isDownloadedCard(sdPath)`
    fn is_downloaded_card(&self, sd_path: Option<&str>) -> bool;
    /// `dolphin.getInstallation(DolphinLaunchType.NETPLAY).netplayLauncherDol` (what it throws).
    fn netplay_launcher_dol(&self) -> ModsResult<String>;
}

pub type ToolPathFn = Arc<dyn Fn() -> BoxFuture<'static, ModsResult<String>> + Send + Sync>;
/// `(uid, code) => room | null`: `@accounts/types`' `PublicModRoom`, as JSON.
/// The [`ModsError::name`] a [`LookupRoomFn`] gives a code that is a P+ room's, not an Other Games room's (the
/// accounts server's 404 `pplus_room`).
pub const PPLUS_ROOM_ERROR: &str = "PplusRoom";
pub type LookupRoomFn = Arc<dyn Fn(String, String) -> BoxFuture<'static, ModsResult<Option<Value>>> + Send + Sync>;
pub type ListRoomsFn = Arc<dyn Fn(String) -> BoxFuture<'static, ModsResult<Vec<Value>>> + Send + Sync>;
pub type CodeDatabaseFn = Arc<dyn Fn(String) -> BoxFuture<'static, ModsResult<Option<String>>> + Send + Sync>;
pub type CollectVffFn = Arc<dyn Fn(String) -> BoxFuture<'static, ModsResult<Option<String>>> + Send + Sync>;
pub type CatalogNewestHook = Arc<dyn Fn(String) -> BoxFuture<'static, ModsResult<Option<CatalogNewest>>> + Send + Sync>;
/// `readDiscInfo(toolPath, discPath)`.
pub type ReadDiscInfoFn = Arc<dyn Fn(String, String) -> BoxFuture<'static, Result<DiscInfo, NodeError>> + Send + Sync>;
/// `discIdentity(toolPath, discPath, onProgress)`.
pub type DiscIdentityFn = Arc<dyn Fn(String, String, Option<ByteProgress>) -> BoxFuture<'static, Result<String, NodeError>> + Send + Sync>;
/// The tests' `vi.spyOn(mods, "join")` as `joinByCode` calls it.
pub type JoinHook = Arc<dyn Fn(ModsJoinOptions) -> BoxFuture<'static, ModsResult<ModsJoinResult>> + Send + Sync>;

/// The manager's arguments after `settings` and `dolphin`; each left `None` takes its default.
pub struct ModsManagerOptions {
    /// `toolPath`: DolphinTool (the bundled Dolphin's, once it is installed).
    pub tool_path: ToolPathFn,
    /// `lookupRoom`: the room with this code (its game), or null when there is none. Default: none.
    pub lookup_room: Option<LookupRoomFn>,
    /// `sdHash`: an SD card's root (DolphinTool sdhash). Default: `sdCardRoot`.
    pub sd_hash: Option<SdHashFn>,
    /// `listings`: room cards' listings on the accounts server. Default: `noListings`.
    pub listings: Option<Arc<dyn SdListingStore>>,
    /// `ownDolphinFolders`: the User folders of the player's own Dolphin. Default: `ownDolphinUserFolders`.
    pub own_dolphin_folders: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
    /// `codeDatabase`: a game's codes in the code database. Default: `fetchCodeDatabase` in the
    /// netplay User folder's `Cache/CodeDatabase`.
    pub code_database: Option<CodeDatabaseFn>,
    /// `roomSaves`: lobbies' saves on the accounts server. Default: `noRoomSaves`.
    pub room_saves: Option<Arc<dyn RoomSaveStore>>,
    /// `collectVff`: P+'s empty collect.vff, null when this computer's is not it. Default: `emptyCollectVff`.
    pub collect_vff: Option<CollectVffFn>,
    /// `Date.now()` (tests and golden runs give their own clock). Default: the system's.
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
    /// `read_disc_info` (the tests' stand-in for disc_info.rs). Default: DolphinTool's header.
    pub read_disc_info: Option<ReadDiscInfoFn>,
    /// `disc_identity` (the tests' stand-in for disc_info.rs). Default: the disc's game data or SHA-1.
    pub disc_identity: Option<DiscIdentityFn>,
    /// `fetch` of the default code database (golden runs give a stand-in). Default: Node's.
    pub code_database_fetch: Option<Arc<dyn ppo_common::download::Transport + Send>>,
}

impl ModsManagerOptions {
    pub fn new(tool_path: ToolPathFn) -> Self {
        ModsManagerOptions {
            tool_path,
            lookup_room: None,
            sd_hash: None,
            listings: None,
            own_dolphin_folders: None,
            code_database: None,
            room_saves: None,
            collect_vff: None,
            now: None,
            read_disc_info: None,
            disc_identity: None,
            code_database_fetch: None,
        }
    }
}

type HashJob = Shared<BoxFuture<'static, ModsResult<Obj>>>;
type Done = Shared<BoxFuture<'static, ()>>;

/// The running room is Play's own (a search): `closing` while its other slots are being closed, one at a time
/// (Dolphin reads a single request file: two written at once left one open).
#[derive(Debug, Clone)]
struct Search {
    /// Which search this is.
    id: u64,
    closing: bool,
    asked_slot: i64,
    asked_at: f64,
    /// The account that hosts it, whose public rooms list is read.
    uid: Option<String>,
    /// When the public rooms were last asked for, and whether that answer is still to come.
    list_at: f64,
    listing: bool,
    /// Another search's room it is about to move to, and since when it was listed.
    seen: Option<(String, f64)>,
    moving: bool,
    /// When this search's lobby was last asked to start (a second player came; docs/design/room-lobby.md).
    start_at: Option<f64>,
}

/// A search that joined (or moved to) another player's room: its own search room if that join fails.
#[derive(Debug, Clone)]
struct MoveBack {
    build_id: String,
    uid: String,
    at: f64,
}

/// The room card's listing fetched last (the SD card question's).
#[derive(Debug, Clone)]
struct LastListing {
    uid: String,
    root: String,
    listing: Vec<u8>,
    at: f64,
}

struct State {
    running: bool,
    status: Option<Value>,
    status_text: String,
    poll_timer: Option<tokio::task::AbortHandle>,
    hashing: IndexMap<String, HashJob>,
    /// The progress of each hash running (`ModsState.hashing`).
    hash_progress: IndexMap<String, Option<f64>>,
    /// The builds being hashed without their card's root (`hashBuild`'s `cardRoot` false).
    hashing_without_root: HashSet<String>,
    controllers: DolphinControllers,
    last_error: Option<String>,
    controllers_read: bool,
    /// The SD card listings this launcher put on the server (by root), not sent again.
    listings_sent: HashSet<String>,
    /// The games hashed again at start (rehashChanged), which a join by code waits for.
    rehashing: Done,
    /// The last refreshBuiltIn: one runs at a time.
    built_in_refresh: Done,
    /// The catalog's games on this computer (dolphin/games), once told; None before.
    catalog_games: Option<Vec<InstalledGame>>,
    /// A catalog game's newest release (ppo-dolphin-games' games.rs `newestRelease`, set by its setup).
    catalog_newest: Option<CatalogNewestHook>,
    /// The catalog games Delete locally took off.
    removed_catalog: HashSet<String>,
    /// The game the running room plays.
    running_build_id: Option<String>,
    /// The tournament set the running room was opened for (`host`'s `tournament`), or None.
    tournament_key: Option<String>,
    /// The running Dolphin plays its game offline (`playOffline`), not a room.
    offline: bool,
    search: Option<Search>,
    /// The public Other Games rooms (`GET /v1/rooms`) as the account `uid` sees them.
    list_rooms: Option<ListRoomsFn>,
    move_back: Option<MoveBack>,
    /// Waiting for Dolphin to close (a search's move).
    closed_waiters: Vec<tokio::sync::oneshot::Sender<()>>,
    last_listing: Option<LastListing>,
}

type Listener = Arc<dyn Fn(&ModsEvent) + Send + Sync>;

pub(crate) struct Inner {
    settings: Arc<dyn ModsSettings>,
    dolphin: Arc<dyn ModsDolphin>,
    tool_path: ToolPathFn,
    lookup_room: LookupRoomFn,
    sd_hash: SdHashFn,
    listings: Arc<dyn SdListingStore>,
    own_dolphin_folders: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    code_database: Option<CodeDatabaseFn>,
    code_database_fetch: Option<Arc<dyn ppo_common::download::Transport + Send>>,
    room_saves: Arc<dyn RoomSaveStore>,
    collect_vff: CollectVffFn,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    read_disc_info: ReadDiscInfoFn,
    disc_identity: DiscIdentityFn,
    state: Mutex<State>,
    /// Taken for a read of the builds and the write of the list made from it.
    builds_lock: Mutex<()>,
    listeners: Mutex<Vec<(u64, Listener)>>,
    next_id: AtomicU64,
    join_hook: Mutex<Option<JoinHook>>,
}

/// The mods manager: one handle, clones are the same manager.
#[derive(Clone)]
pub struct ModsManager(pub(crate) Arc<Inner>);

fn done() -> Done {
    async {}.boxed().shared()
}

/// The undefined value (`ppo_ipc::js::undefined()`).
pub(crate) fn undef() -> Value {
    ppo_ipc::js::undefined()
}

/// A number as the bridge writes it (a whole number without ".0").
pub(crate) fn num(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 9.2e18 && !(n == 0.0 && n.is_sign_negative()) {
        Value::from(n as i64)
    } else {
        ppo_common::js_value::JsValue::Number(n).to_wire()
    }
}

/// `string | null`.
pub(crate) fn str_or_null(s: Option<&str>) -> Value {
    s.map_or(Value::Null, |s| Value::String(s.to_owned()))
}

/// A field's text (None: absent, null, undefined or not text).
pub(crate) fn text<'a>(b: &'a Obj, key: &str) -> Option<&'a str> {
    b.get(key).and_then(Value::as_str)
}

/// A field's text when it is truthy (a non-empty string).
pub(crate) fn truthy_text<'a>(b: &'a Obj, key: &str) -> Option<&'a str> {
    text(b, key).filter(|s| !s.is_empty())
}

/// JavaScript's truthiness of a value (the undefined tag is falsy).
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(v @ Value::Object(_)) => !ppo_ipc::js::is_undefined(v) && ppo_common::js_value::JsValue::from_wire(v).truthy(),
        Some(Value::Array(_)) => true,
    }
}

/// `x === undefined` (absent, or the undefined tag).
pub(crate) fn is_undef(v: Option<&Value>) -> bool {
    v.is_none_or(ppo_ipc::js::is_undefined)
}

/// `x == null`.
pub(crate) fn is_nullish(v: Option<&Value>) -> bool {
    is_undef(v) || v.is_some_and(Value::is_null)
}

/// `{ ...b, key: value }` on the object in place: a key there keeps its place.
pub(crate) fn set(b: &mut Obj, key: &str, value: Value) {
    b.insert(key.to_owned(), value);
}

/// `delete b[key]`.
pub(crate) fn del(b: &mut Obj, key: &str) {
    b.shift_remove(key);
}

/// The build read as `types::ModBuild` (an undefined value as absent). A stored build with a value
/// of another type than the type's is read field by field, what does not fit left out.
pub(crate) fn typed(b: &Obj) -> ModBuild {
    let plain = ppo_ipc::js::plain(Value::Object(b.clone()));
    if let Ok(build) = serde_json::from_value::<ModBuild>(plain.clone()) {
        return build;
    }
    let mut build = ModBuild::default();
    if let Value::Object(map) = plain {
        for (key, value) in map {
            let mut one = Map::new();
            one.insert("id".into(), Value::String(String::new()));
            one.insert("name".into(), Value::String(String::new()));
            one.insert("discPath".into(), Value::String(String::new()));
            one.insert("launcherPath".into(), Value::Null);
            one.insert("sdPath".into(), Value::Null);
            one.insert("hash".into(), Value::Null);
            one.insert("hashKey".into(), Value::Null);
            one.insert(key.clone(), value);
            if let Ok(single) = serde_json::from_value::<ModBuild>(Value::Object(one)) {
                merge_field(&mut build, &single, &key);
            }
        }
    }
    build
}

fn merge_field(build: &mut ModBuild, single: &ModBuild, key: &str) {
    match key {
        "id" => build.id = single.id.clone(),
        "name" => build.name = single.name.clone(),
        "autoName" => build.auto_name = single.auto_name,
        "discPath" => build.disc_path = single.disc_path.clone(),
        "launcherPath" => build.launcher_path = single.launcher_path.clone(),
        "sdPath" => build.sd_path = single.sd_path.clone(),
        "cardCodes" => build.card_codes = single.card_codes.clone(),
        "gameId" => build.game_id = single.game_id.clone(),
        "revision" => build.revision = single.revision,
        "gameTitle" => build.game_title = single.game_title.clone(),
        "platform" => build.platform = single.platform,
        "titleId" => build.title_id = single.title_id.clone(),
        "hash" => build.hash = single.hash.clone(),
        "parts" => build.parts = single.parts.clone(),
        "hashKey" => build.hash_key = single.hash_key.clone(),
        "sdHashKey" => build.sd_hash_key = single.sd_hash_key.clone(),
        "builtIn" => build.built_in = single.built_in,
        "builtInGame" => build.built_in_game = single.built_in_game,
        "catalogId" => build.catalog_id = single.catalog_id.clone(),
        "catalogRelease" => build.catalog_release = single.catalog_release.clone(),
        "plusFamily" => build.plus_family = single.plus_family.clone(),
        "missing" => build.missing = single.missing,
        "codes" => build.codes = single.codes.clone(),
        _ => {}
    }
}

/// `build.parts` read as `ModBuildParts` (None: absent, null or not an object of that shape).
pub(crate) fn parts_of(b: &Obj) -> Option<ModBuildParts> {
    match b.get("parts") {
        Some(v @ Value::Object(_)) if !ppo_ipc::js::is_undefined(v) => serde_json::from_value(ppo_ipc::js::plain(v.clone())).ok(),
        _ => None,
    }
}

/// `build.parts?.<key>` as text.
pub(crate) fn part_text<'a>(b: &'a Obj, key: &str) -> Option<&'a str> {
    b.get("parts").and_then(|p| p.get(key)).and_then(Value::as_str)
}

/// `build.revision` as `readDiscInfo`'s number (None: absent or null).
pub(crate) fn revision_of(b: &Obj) -> Option<f64> {
    b.get("revision").and_then(Value::as_f64)
}

/// The same file (Windows and macOS do not tell "User" from "user").
pub(crate) fn same_path(a: Option<&str>, b: Option<&str>) -> bool {
    let a = a.filter(|s| !s.is_empty());
    let b = b.filter(|s| !s.is_empty());
    match (a, b) {
        (Some(a), Some(b)) => {
            let norm = |p: &str| {
                let resolved = node_path::resolve(&[p]);
                if cfg!(target_os = "linux") {
                    resolved
                } else {
                    resolved.to_lowercase()
                }
            };
            norm(a) == norm(b)
        }
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// `(await stat(file).catch(() => null))?.isFile()`.
pub(crate) async fn is_file(file: &str) -> bool {
    let file = file.to_owned();
    tokio::task::spawn_blocking(move || ppo_common::fs_stat::metadata(&file).is_ok_and(|m| m.is_file())).await.unwrap_or(false)
}

/// A room as `@accounts/types`' `PublicModRoom` has it, for reading its fields (the room itself is
/// passed along as the JSON it is).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PublicModRoom {
    pub code: String,
    pub build: ModRoomBuild,
    pub host_name: Option<String>,
    pub host_uid: Option<String>,
    pub players: f64,
    pub open: f64,
    pub started: Option<bool>,
}

impl PublicModRoom {
    pub fn read(room: &Value) -> PublicModRoom {
        let plain = ppo_ipc::js::plain(room.clone());
        if let Ok(read) = serde_json::from_value::<PublicModRoom>(plain.clone()) {
            return read;
        }
        // A field of another type: the others.
        let mut out = PublicModRoom::default();
        if let Some(map) = plain.as_object() {
            if let Some(code) = map.get("code").and_then(Value::as_str) {
                out.code = code.to_owned();
            }
            if let Some(build) = map.get("build").and_then(|b| serde_json::from_value::<ModRoomBuild>(b.clone()).ok()) {
                out.build = build;
            }
            out.host_name = map.get("hostName").and_then(Value::as_str).map(str::to_owned);
            out.host_uid = map.get("hostUid").and_then(Value::as_str).map(str::to_owned);
            out.players = map.get("players").and_then(Value::as_f64).unwrap_or(f64::NAN);
            out.open = map.get("open").and_then(Value::as_f64).unwrap_or(f64::NAN);
            out.started = map.get("started").and_then(Value::as_bool);
        }
        out
    }
}

/// A room code as players type it: letters and digits (mm's codes are upper case).
pub fn normalize_room_code(code: &str) -> Option<String> {
    let c = ppo_dolphin_base::hand_off_target::correct_room_code(&js::trim(code).to_uppercase());
    let ok = (2..=16).contains(&c.len()) && c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    ok.then_some(c)
}

/// Control characters (a pasted name) are dropped.
pub(crate) fn clean_name(name: &str, fallback: &str) -> String {
    let printable: String = name.chars().filter(|&c| c >= ' ' && c != '\u{7f}').collect();
    let n = js::slice(js::trim(&printable), 0, Some(MAX_BUILD_NAME));
    if n.is_empty() {
        js::slice(fallback, 0, Some(MAX_BUILD_NAME))
    } else {
        n
    }
}

/// A game's codes in the code database (geckocodes.org's text), null when it has none. A copy
/// fetched in the last week is used, or an older one when the database can't be reached.
pub async fn fetch_code_database(
    cache_dir: &str,
    game_id: &str,
    now: f64,
    fetch: Option<Arc<dyn ppo_common::download::Transport + Send>>,
) -> ModsResult<Option<String>> {
    let id_ok = (4..=6).contains(&game_id.len()) && game_id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if !id_ok {
        return Ok(None);
    }
    let file = node_path::join(&[cache_dir, &format!("{game_id}.txt")]);
    let cached_at = {
        let file = file.clone();
        tokio::task::spawn_blocking(move || ppo_common::fs_stat::metadata(&file).ok().map(|m| ppo_common::node_fs::mtime_ms(&m))).await.ok().flatten()
    };
    let cached = match cached_at {
        Some(_) => {
            let file = file.clone();
            tokio::task::spawn_blocking(move || std::fs::read(&file).ok().map(|b| String::from_utf8_lossy(&b).into_owned())).await.ok().flatten()
        }
        None => None,
    };
    if let (Some(cached), Some(at)) = (&cached, cached_at) {
        if now - at < CODE_DATABASE_KEEP_MS {
            return Ok(Some(cached.clone()).filter(|c| !c.is_empty()));
        }
    }
    let url = format!("{CODE_DATABASE_URL}{game_id}");
    let attempt = async {
        let transport: Arc<dyn ppo_common::download::Transport + Send> = fetch.unwrap_or_else(|| Arc::new(ppo_common::node_fetch::NodeFetch));
        let fetched = tokio::time::timeout(std::time::Duration::from_millis(15000), async {
            let response = transport.fetch(&url, &[]).await.map_err(|e| ModsError::named(e_name(&e), e.message().to_owned()))?;
            if !(200..300).contains(&response.status) && response.status != 404 {
                return Err(ModsError::new(format!("The code database answered {}.", response.status)));
            }
            let mut text = Vec::new();
            if (200..300).contains(&response.status) {
                if let Some(mut body) = response.body {
                    while let Some(piece) = body.chunk().await.map_err(|e| ModsError::named(e_name(&e), e.message().to_owned()))? {
                        text.extend_from_slice(&piece);
                    }
                }
            }
            Ok(String::from_utf8_lossy(&text).into_owned())
        })
        .await
        .unwrap_or_else(|_| Err(ModsError::named("TimeoutError", "The operation was aborted due to timeout")))?;
        let dir = cache_dir.to_owned();
        let target = file.clone();
        let body = fetched.clone();
        tokio::task::spawn_blocking(move || -> ModsResult<()> {
            crate::save_import::mkdir_p(&dir).map_err(ModsError::from)?;
            std::fs::write(&target, body.as_bytes()).map_err(|e| ModsError::from(NodeError::from_io(&e, "open", &target)))
        })
        .await
        .unwrap_or_else(|_| Err(ModsError::new("write")))?;
        Ok::<_, ModsError>(fetched)
    };
    match attempt.await {
        Ok(text) => Ok(Some(text).filter(|t| !t.is_empty())),
        Err(err) => {
            if let Some(cached) = cached {
                LOG.warn(format!("The code database for {game_id}: {err}; using the copy kept before"));
                return Ok(Some(cached).filter(|c| !c.is_empty()));
            }
            Err(err)
        }
    }
}

fn e_name(err: &ppo_common::fetch_error::JsError) -> String {
    let text = err.to_string();
    match text.split_once(": ") {
        Some((name, _)) if !name.contains(' ') => name.to_owned(),
        _ => "Error".to_owned(),
    }
}

impl ModsManager {
    /// `new ModsManager(settings, dolphin, toolPath, ...)`.
    pub fn new(settings: Arc<dyn ModsSettings>, dolphin: Arc<dyn ModsDolphin>, options: ModsManagerOptions) -> Self {
        let ModsManagerOptions {
            tool_path,
            lookup_room,
            sd_hash,
            listings,
            own_dolphin_folders,
            code_database,
            room_saves,
            collect_vff,
            now,
            read_disc_info,
            disc_identity,
            code_database_fetch,
        } = options;
        let inner = Inner {
            settings,
            dolphin,
            tool_path,
            lookup_room: lookup_room.unwrap_or_else(|| Arc::new(|_, _| async { Ok(None) }.boxed())),
            sd_hash: sd_hash.unwrap_or_else(crate::sd_hash::sd_card_root_fn),
            listings: listings.unwrap_or_else(|| Arc::new(NoListings)),
            own_dolphin_folders: own_dolphin_folders.unwrap_or_else(|| {
                Arc::new(|| {
                    // os.homedir() and process.platform.
                    let (platform, home_var) = if cfg!(windows) {
                        ("win32", "USERPROFILE")
                    } else if cfg!(target_os = "macos") {
                        ("darwin", "HOME")
                    } else {
                        ("linux", "HOME")
                    };
                    let home = std::env::var(home_var).unwrap_or_default();
                    crate::save_import::own_dolphin_user_folders(platform, &home, &|name| std::env::var(name).ok())
                })
            }),
            code_database,
            code_database_fetch,
            room_saves: room_saves.unwrap_or_else(|| Arc::new(NoRoomSaves)),
            collect_vff: collect_vff.unwrap_or_else(|| {
                Arc::new(|user| {
                    async move { crate::room_save::empty_collect_vff(&user, crate::room_save::EMPTY_COLLECT_VFF_SHA256).await.map_err(ModsError::from) }.boxed()
                })
            }),
            now: now.unwrap_or_else(|| Arc::new(js::date_now)),
            read_disc_info: read_disc_info
                .unwrap_or_else(|| Arc::new(|tool, disc| async move { crate::disc_info::read_disc_info(&tool, &disc, None).await }.boxed())),
            disc_identity: disc_identity.unwrap_or_else(|| {
                Arc::new(|tool, disc, progress| async move { crate::disc_info::disc_identity(&tool, &disc, progress, None, None).await }.boxed())
            }),
            state: Mutex::new(State {
                running: false,
                status: None,
                status_text: String::new(),
                poll_timer: None,
                hashing: IndexMap::new(),
                hash_progress: IndexMap::new(),
                hashing_without_root: HashSet::new(),
                controllers: DolphinControllers::default(),
                last_error: None,
                controllers_read: false,
                listings_sent: HashSet::new(),
                rehashing: done(),
                built_in_refresh: done(),
                catalog_games: None,
                catalog_newest: None,
                removed_catalog: HashSet::new(),
                running_build_id: None,
                tournament_key: None,
                offline: false,
                search: None,
                list_rooms: None,
                move_back: None,
                closed_waiters: Vec::new(),
                last_listing: None,
            }),
            builds_lock: Mutex::new(()),
            listeners: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            join_hook: Mutex::new(None),
        };
        ModsManager(Arc::new(inner))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap()
    }

    pub(crate) fn now(&self) -> f64 {
        (self.0.now)()
    }

    pub(crate) fn user(&self) -> String {
        self.0.dolphin.netplay_user_folder()
    }

    pub(crate) async fn tool(&self) -> ModsResult<String> {
        (self.0.tool_path)().await
    }

    pub(crate) async fn read_disc_info(&self, disc: &str) -> ModsResult<DiscInfo> {
        let tool = self.tool().await?;
        Ok((self.0.read_disc_info)(tool, disc.to_owned()).await?)
    }

    pub(crate) async fn lookup_room(&self, uid: &str, code: &str) -> ModsResult<Option<Value>> {
        (self.0.lookup_room)(uid.to_owned(), code.to_owned()).await
    }

    /// The tests' `vi.spyOn(mods, "join")`, as `joinByCode` calls it.
    #[doc(hidden)]
    pub fn set_join_hook(&self, hook: Option<JoinHook>) {
        *self.0.join_hook.lock().unwrap() = hook;
    }

    /// `catalogNewest`: a catalog game's newest release (set by dolphin/games): a mod plays online on it.
    pub fn set_catalog_newest(&self, hook: Option<CatalogNewestHook>) {
        self.state().catalog_newest = hook;
    }

    pub fn catalog_newest(&self) -> Option<CatalogNewestHook> {
        self.state().catalog_newest.clone()
    }

    /// `settings.get()` in the bridge's form.
    pub(crate) fn settings_value(&self) -> Value {
        self.0.settings.get()
    }

    /// `this.settings.get().settings?.isoPath || null`.
    pub(crate) fn iso_path(&self) -> Option<String> {
        let settings = self.settings_value();
        settings.get("settings").and_then(|s| s.get("isoPath")).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned)
    }

    /// `this.settings.get().modBuilds ?? []`.
    pub fn builds(&self) -> Vec<Obj> {
        match self.settings_value().get("modBuilds") {
            Some(Value::Array(items)) => items.iter().filter_map(|v| v.as_object().filter(|_| !ppo_ipc::js::is_undefined(v)).cloned()).collect(),
            _ => Vec::new(),
        }
    }

    /// The builds read as `types::ModBuild`.
    pub fn typed_builds(&self) -> Vec<ModBuild> {
        self.builds().iter().map(typed).collect()
    }

    pub(crate) fn find_build(&self, id: &str) -> ModsResult<Obj> {
        self.builds().into_iter().find(|b| text(b, "id") == Some(id)).ok_or_else(|| ModsError::new("That build is gone."))
    }

    pub(crate) fn build_by_id(&self, id: &str) -> Option<Obj> {
        self.builds().into_iter().find(|b| text(b, "id") == Some(id))
    }

    /// `saveBuilds(builds)`.
    pub(crate) async fn save_builds(&self, builds: Vec<Obj>) -> ModsResult<()> {
        let saved = {
            let _lock = self.0.builds_lock.lock().unwrap();
            self.0.settings.update_setting("modBuilds", Value::Array(builds.into_iter().map(Value::Object).collect()))
        };
        saved.await?;
        self.emit_state();
        Ok(())
    }

    /// `saveBuilds(this.builds().map(...))` and the like: the list made from the builds as they are now.
    pub(crate) async fn save_builds_with(&self, change: impl FnOnce(Vec<Obj>) -> Vec<Obj>) -> ModsResult<()> {
        let saved = {
            let _lock = self.0.builds_lock.lock().unwrap();
            let next = change(self.builds());
            self.0.settings.update_setting("modBuilds", Value::Array(next.into_iter().map(Value::Object).collect()))
        };
        saved.await?;
        self.emit_state();
        Ok(())
    }

    /// `saveBuilds(this.builds().map((b) => (b.id === id ? build : b)))`.
    pub(crate) async fn replace_build(&self, id: &str, build: Obj) -> ModsResult<()> {
        self.save_builds_with(|builds| builds.into_iter().map(|b| if text(&b, "id") == Some(id) { build.clone() } else { b }).collect()).await
    }

    pub fn on_event(&self, listener: impl Fn(&ModsEvent) + Send + Sync + 'static) -> u64 {
        let id = self.0.next_id.fetch_add(1, Ordering::SeqCst);
        self.0.listeners.lock().unwrap().push((id, Arc::new(listener)));
        id
    }

    /// The function `onEvent` returns.
    pub fn off_event(&self, id: u64) -> bool {
        let mut listeners = self.0.listeners.lock().unwrap();
        let before = listeners.len();
        listeners.retain(|(i, _)| *i != id);
        listeners.len() != before
    }

    pub(crate) fn emit(&self, event: ModsEvent) {
        let listeners: Vec<Listener> = self.0.listeners.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener(&event);
        }
    }

    pub(crate) fn emit_state(&self) {
        let mut state = self.get_state();
        // (The event is `{ type, state }`: a stored controller that contains itself is one object
        // deeper there than in the state alone.)
        state.controller = ppo_common::js_payload::shift_refs(&state.controller, 1);
        self.emit(ModsEvent::State { state: Box::new(state) });
    }

    pub fn get_state(&self) -> ModsState {
        let first = {
            let mut st = self.state();
            let first = !st.controllers_read;
            st.controllers_read = true;
            first
        };
        if first {
            let this = self.clone();
            tokio::spawn(async move { this.refresh_controllers().await });
        }
        let builds = self.builds();
        // (`settings.modsController ?? default`: what the page stored, whatever it is.)
        let controller = match self.settings_value().get("modsController") {
            Some(v) if !v.is_null() && !ppo_ipc::js::is_undefined(v) => v.clone(),
            _ => Value::String(crate::controllers::default_controller_kind(&self.state().controllers).as_str().to_owned()),
        };
        let room_games = self.room_games();
        let st = self.state();
        let mut disc_alone = Map::new();
        for b in &builds {
            if let Some(disc) = parts_of(b).map(|p| p.disc) {
                disc_alone.insert(disc.clone(), Value::String(disc_alone_hash(&disc)));
            }
        }
        ModsState {
            builds: builds.into_iter().map(Value::Object).collect(),
            running: st.running,
            status: st.status.clone(),
            last_error: st.last_error.clone(),
            controller,
            controllers: st.controllers.clone(),
            hashing: st.hash_progress.iter().map(|(k, v)| (k.clone(), v.map_or(Value::Null, num))).collect(),
            running_build_id: if st.running { st.running_build_id.clone() } else { None },
            offline: st.running && st.offline,
            disc_alone,
            room_games,
            search: st.running && st.search.is_some(),
            tournament: if st.running { st.tournament_key.clone() } else { None },
        }
    }

    /// The game the player joins each room mod with, by the room's build hash (`setRoomGame`).
    pub(crate) fn room_games(&self) -> Value {
        match self.settings_value().get("modRoomGames") {
            Some(v) if !is_nullish(Some(v)) => v.clone(),
            _ => Value::Object(Map::new()),
        }
    }

    /// The room list's "Joins with" (Sarah's board, 2026-11-01): rooms of the mod whose build hash is
    /// `roomHash` join with this game from now on, or with the launcher's own pick again (null).
    pub async fn set_room_game(&self, room_hash: &str, build_id: Option<&str>) -> ModsResult<()> {
        if let Some(id) = build_id {
            self.find_build(id)?;
        }
        let mut games = match self.room_games() {
            Value::Object(map) => map,
            other => ppo_common::js_value::JsValue::from_wire(&other).as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.to_wire())).collect()).unwrap_or_default(),
        };
        match build_id {
            None => {
                games.shift_remove(room_hash);
            }
            Some(id) => {
                games.insert(room_hash.to_owned(), Value::String(id.to_owned()));
            }
        }
        self.0.settings.update_setting("modRoomGames", Value::Object(games)).await?;
        self.emit_state();
        Ok(())
    }

    /// What the player plays with: their pick, else a Wii Remote if only that is set up in Dolphin.
    pub fn controller(&self) -> ModsController {
        let picked = self.settings_value().get("modsController").cloned();
        match picked.as_ref().and_then(|v| serde_json::from_value::<ModsController>(v.clone()).ok()) {
            Some(controller) => controller,
            None => crate::controllers::default_controller_kind(&self.state().controllers),
        }
    }

    /// The player closed the message saying why the last Dolphin closed (lastError): it stays gone
    /// when Home > Other Games is opened again, until another Dolphin closes with one.
    pub fn dismiss_error(&self) {
        {
            let mut st = self.state();
            if st.last_error.is_none() {
                return;
            }
            st.last_error = None;
        }
        self.emit_state();
    }

    pub async fn refresh_controllers(&self) {
        let next = crate::controllers::read_dolphin_controllers(&self.user()).await;
        let changed = {
            let mut st = self.state();
            let changed = serde_json::to_string(&next).ok() != serde_json::to_string(&st.controllers).ok();
            if changed {
                st.controllers = next;
            }
            changed
        };
        if changed {
            self.emit_state();
        }
    }

    pub async fn set_controller(&self, controller: ModsController) -> ModsResult<()> {
        self.set_controller_js(&ppo_common::js_value::JsValue::String(controller.as_str().to_owned())).await
    }

    /// `set_controller` with what the page sent, kept as it is (setup.rs). A room running is told
    /// a controller the manager knows (`gc`, `wiimote`); another value is not written to it (README.md).
    pub async fn set_controller_js(&self, value: &ppo_common::js_value::JsValue) -> ModsResult<()> {
        self.0.settings.update_setting("modsController", value.to_wire()).await?;
        self.emit_state();
        let Ok(controller) = serde_json::from_value::<ModsController>(value.to_wire()) else {
            return Ok(());
        };
        if self.state().running {
            // Dolphin takes it at its next frame (Machine::SetLocalController) and tells the room.
            crate::room_files::write_mod_room_request(&self.0.dolphin.netplay_online_dir(), ModRoomRequest::Controller { controller }).await?;
        }
        Ok(())
    }

    /// Dolphin's Controllers settings: over the room's game, or in a Dolphin of their own (closing
    /// them closes it, and the menu reads what they set).
    pub async fn configure_controllers(&self) -> ModsResult<()> {
        if self.state().running {
            crate::room_files::write_mod_room_request(&self.0.dolphin.netplay_online_dir(), ModRoomRequest::Configure).await?;
            return Ok(());
        }
        if self.0.dolphin.is_netplay_running() && !self.0.dolphin.close_netplay_for_other_game().await? {
            return Err(ModsError::new(self.0.dolphin.netplay_open_message()));
        }
        let this = self.clone();
        let on_close: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let this = this.clone();
            tokio::spawn(async move { this.refresh_controllers().await });
        });
        self.0.dolphin.configure_netplay_dolphin(vec!["--controllers".to_owned()], on_close).await
    }

    pub async fn inspect_folder(&self, folder: &str) -> ModsResult<crate::folder_import::FolderParts> {
        Ok(crate::folder_import::find_mod_parts(folder).await?)
    }

    /// The catalog game the running room plays, if it is one.
    pub fn running_catalog_id(&self) -> Option<String> {
        let (running, id) = {
            let st = self.state();
            (st.running, st.running_build_id.clone())
        };
        if !running {
            return None;
        }
        self.builds().into_iter().find(|b| text(b, "id") == id.as_deref()).and_then(|b| truthy_text(&b, "catalogId").map(str::to_owned))
    }

    pub(crate) fn set_hash_progress(&self, id: &str, fraction: Option<f64>) {
        let first = {
            let mut st = self.state();
            let first = !st.hash_progress.contains_key(id);
            st.hash_progress.insert(id.to_owned(), fraction);
            first
        };
        if first {
            self.emit_state();
        }
        self.emit(ModsEvent::HashProgress { progress: ModsHashProgress { id: id.to_owned(), fraction } });
    }

    /// The code database for a game (`this.codeDatabase`).
    pub(crate) async fn code_database(&self, game_id: &str) -> ModsResult<Option<String>> {
        match &self.0.code_database {
            Some(f) => f(game_id.to_owned()).await,
            None => {
                let dir = node_path::join(&[&self.user(), "Cache", "CodeDatabase"]);
                fetch_code_database(&dir, game_id, self.now(), self.0.code_database_fetch.clone()).await
            }
        }
    }

    /// Where the public rooms are read from (setup.rs: the accounts server).
    pub fn set_room_list(&self, list: ListRoomsFn) {
        self.state().list_rooms = Some(list);
    }
}

/// What dolphin/games' setup takes of the manager (`setupGamesIpc`'s `mods`).
impl ppo_dolphin_games::setup::GamesMods for ModsManager {
    fn set_catalog_games(&self, list: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, ppo_dolphin_games::GamesResult<()>> {
        let job = ModsManager::set_catalog_games(self, list, removed);
        async move {
            job.await;
            Ok(())
        }
        .boxed()
    }

    fn player_cards_of(&self, card_root: Option<String>, launcher_sha256: Option<String>) -> BoxFuture<'static, ppo_dolphin_games::GamesResult<Vec<String>>> {
        let this = self.clone();
        async move { Ok(ModsManager::player_cards_of(&this, card_root.as_deref(), launcher_sha256.as_deref()).await) }.boxed()
    }

    fn running_catalog_id(&self) -> Option<String> {
        ModsManager::running_catalog_id(self)
    }

    fn set_catalog_newest(&self, hook: ppo_dolphin_games::setup::CatalogNewestHook) {
        let hook: CatalogNewestHook = Arc::new(move |id| {
            let found = hook(id);
            async move { Ok(found.await) }.boxed()
        });
        ModsManager::set_catalog_newest(self, Some(hook));
    }
}

/// `matchRoom`'s `discAlone`: the build hash of a disc played alone.
pub(crate) fn disc_alone_hash(disc: &str) -> String {
    crate::build_hash_text::combine_build_hash(&ModBuildParts { disc: disc.to_owned(), launcher: None, sd: false, sd_card: None, codes: None })
}

/// A hash key's version and disc part (`buildHashKey`): two games with the same one on the same
/// file have the same disc part.
pub(crate) fn disc_key_of(hash_key: &str) -> String {
    hash_key.split('|').take(2).collect::<Vec<_>>().join("|")
}
