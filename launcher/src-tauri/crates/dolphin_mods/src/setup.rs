//! The mods endpoints: the mods manager made with the accounts server's rooms, card listings and room
//! saves, its start-up jobs, its events to the page, and a handler for each channel of ipc.rs. The
//! Dolphin manager and the accounts manager are traits here (README.md).

use std::sync::Arc;

use futures::future::{BoxFuture, FutureExt};
use ppo_common::node_error::NodeError;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{json, Value};

use crate::ipc::*;
use crate::payload as js;
use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use crate::mods_manager::{ModsDolphin, ModsError, ModsManager, ModsManagerOptions, ModsResult, ModsSettings, Obj, PPLUS_ROOM_ERROR};
use crate::online_release::{catalog_games_first, on_newest_release, CatalogNewest};
use crate::plus_family::{identify_plus_family_card, PlusFamilyGame};
use crate::room_save::RoomSaveStore;
use crate::sd_listing::SdListingStore;
use crate::types::*;

const LOG: Scope = Scope::new("dolphin/mods");

/// A failed call of the accounts manager (`result.error`): its code, HTTP status and message.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountsFailure {
    /// `error.code` ("unknown_room", ...), "" when it has none.
    pub code: String,
    /// `error.status`, 0 when there was no answer.
    pub status: f64,
    pub message: String,
}

pub type AccountsResult<T> = Result<T, AccountsFailure>;

/// What the endpoints call of the accounts manager.
pub trait ModsAccounts: Send + Sync {
    /// `accountsManager.modRoom(uid, code)`: the room (`PublicModRoom`, as JSON).
    fn mod_room(&self, uid: &str, code: &str) -> BoxFuture<'static, AccountsResult<Value>>;
    /// `accountsManager.uploadSdListing(uid, root, listing)`
    fn upload_sd_listing(&self, uid: &str, root: &str, listing: Vec<u8>) -> BoxFuture<'static, AccountsResult<()>>;
    /// `accountsManager.sdListing(uid, root)`
    fn sd_listing(&self, uid: &str, root: &str) -> BoxFuture<'static, AccountsResult<Vec<u8>>>;
    /// `accountsManager.uploadRoomSave(uid, key, pack)`
    fn upload_room_save(&self, uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, AccountsResult<()>>;
    /// `accountsManager.roomSave(uid, key)`
    fn room_save(&self, uid: &str, key: &str) -> BoxFuture<'static, AccountsResult<Vec<u8>>>;
    /// `accountsManager.rooms(uid)`: the rooms answer (`{ modRooms?, ... }`, as JSON).
    fn rooms(&self, uid: &str) -> BoxFuture<'static, AccountsResult<Value>>;
}

/// The builds DolphinManager plays replays and renders of a supported mod with (`dolphinManager.modBuilds`).
pub type ModBuildsFn = Arc<dyn Fn() -> Vec<Value> + Send + Sync>;

/// What the endpoints call of the Dolphin manager beyond what the mods manager does (`ModsDolphin`).
pub trait ModsDolphinSetup: Send + Sync {
    /// `await dolphinManager.bundledDolphinReady()`
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, ModsResult<()>>;
    /// `dolphinManager.dolphinToolPath()`
    fn dolphin_tool_path(&self) -> ModsResult<String>;
    /// `dolphinManager.modBuilds = builds`
    fn set_mod_builds(&self, builds: ModBuildsFn);
    /// `dolphinManager.launchPlusFamilyDolphin(build)`: `PlusFamilyLaunchResult` as JSON.
    fn launch_plus_family_dolphin(&self, build: Value) -> BoxFuture<'static, ModsResult<Value>>;
}

/// What [`setup`] takes, the shell's `open_path` among them.
pub struct ModsSetup {
    pub settings: Arc<dyn ModsSettings>,
    pub dolphin: Arc<dyn ModsDolphin>,
    pub dolphin_setup: Arc<dyn ModsDolphinSetup>,
    pub accounts: Arc<dyn ModsAccounts>,
    /// `shell.openPath(path)`: "" when it opened, else the error text.
    pub open_path: Arc<dyn Fn(String) -> BoxFuture<'static, String> + Send + Sync>,
    /// The manager's other options (tests: the disc checks, the SD card root); the tool path, the
    /// room lookup and the two stores are set here.
    pub base: Option<ModsManagerOptions>,
}

fn accounts_error(err: AccountsFailure) -> NodeError {
    NodeError::plain(err.message)
}

struct ListingStore(Arc<dyn ModsAccounts>);

impl SdListingStore for ListingStore {
    fn upload(&self, uid: &str, root: &str, listing: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        let call = self.0.upload_sd_listing(uid, root, listing);
        async move { call.await.map_err(accounts_error) }.boxed()
    }
    fn fetch(&self, uid: &str, root: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        let call = self.0.sd_listing(uid, root);
        async move {
            match call.await {
                Ok(listing) => Ok(Some(listing)),
                Err(err) if err.status == 404.0 => Ok(None),
                Err(err) => Err(accounts_error(err)),
            }
        }
        .boxed()
    }
}

struct SaveStore(Arc<dyn ModsAccounts>);

impl RoomSaveStore for SaveStore {
    fn upload(&self, uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        let call = self.0.upload_room_save(uid, key, pack);
        async move { call.await.map_err(accounts_error) }.boxed()
    }
    fn fetch(&self, uid: &str, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        let call = self.0.room_save(uid, key);
        async move {
            match call.await {
                Ok(pack) => Ok(Some(pack)),
                Err(err) if err.status == 404.0 => Ok(None),
                Err(err) => Err(accounts_error(err)),
            }
        }
        .boxed()
    }
}

/// A uid the page sent: a falsy one is none (every read of it is `uid &&` or `!uid`); another is
/// named by its text.
fn uid_arg(v: &JsValue) -> Option<String> {
    (!js::falsy(v)).then(|| js::string_of(v))
}

/// `options.sdSync`: falsy is none; "yes" and "overwrite" are the answers; anything else is kept.
fn sd_sync_arg(v: &JsValue) -> Option<ModsSdChoice> {
    match v {
        _ if js::falsy(v) => None,
        JsValue::String(s) if s == "yes" => Some(ModsSdChoice::Yes),
        JsValue::String(s) if s == "overwrite" => Some(ModsSdChoice::Overwrite),
        other => Some(ModsSdChoice::Other(other.to_wire())),
    }
}

/// A String object's text.
fn string_of_wrapped(v: &JsValue) -> String {
    js::string_of(&js_payload::wrapped(v).unwrap_or(JsValue::Undefined))
}

/// A flag the page sent, read for its truth.
fn flag_arg(v: &JsValue) -> Option<bool> {
    (!js::falsy(v)).then_some(true)
}

/// `normalizeRoomCode(options.code)`'s `code.trim()` (the bundle names the code `n`).
fn code_arg(v: &JsValue) -> ModsResult<String> {
    match v {
        JsValue::String(s) => Ok(s.clone()),
        // (A String object has trim, which gives its text.)
        JsValue::Other(_) if js_payload::tag(v) == Some("stringObject") => code_arg(&js_payload::wrapped(v).unwrap_or(JsValue::Undefined)),
        JsValue::Undefined | JsValue::Null => Err(js::type_error(format!("Cannot read properties of {} (reading 'trim')", js::string_of(v)))),
        _ => Err(js::type_error("n.trim is not a function")),
    }
}

/// `join(options)`'s reads: the code first, then the rest as the manager takes them (a falsy
/// `sdSync` is none, another that is no answer is passed on as it is).
fn join_options(p: &JsValue) -> ModsResult<ModsJoinOptions> {
    let code = code_arg(&js::read(p, "code")?)?;
    Ok(ModsJoinOptions {
        build_id: js::id_arg(&js::prop(p, "buildId")),
        code,
        uid: uid_arg(&js::prop(p, "uid")),
        sd_sync: sd_sync_arg(&js::prop(p, "sdSync")),
        disc_only: flag_arg(&js::prop(p, "discOnly")),
        search: flag_arg(&js::prop(p, "search")),
        trust_host: flag_arg(&js::prop(p, "trustHost")),
    })
}

fn text<'a>(b: &'a Obj, key: &str) -> Option<&'a str> {
    b.get(key).and_then(Value::as_str)
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(v) => !ppo_ipc::js::is_undefined(v),
    }
}

/// A build read as `ModBuild` (the stored object's fields of another type are left out).
fn typed(b: &Obj) -> ModBuild {
    serde_json::from_value(ppo_ipc::js::plain(Value::Object(b.clone()))).unwrap_or_else(|_| ModBuild {
        id: text(b, "id").unwrap_or_default().to_owned(),
        name: text(b, "name").unwrap_or_default().to_owned(),
        disc_path: text(b, "discPath").unwrap_or_default().to_owned(),
        launcher_path: text(b, "launcherPath").map(str::to_owned),
        sd_path: text(b, "sdPath").map(str::to_owned),
        catalog_id: text(b, "catalogId").map(str::to_owned),
        catalog_release: text(b, "catalogRelease").map(str::to_owned),
        ..ModBuild::default()
    })
}

fn plus_family_game(b: &Obj) -> PlusFamilyGame {
    PlusFamilyGame { sd_path: text(b, "sdPath").map(str::to_owned), launcher_path: text(b, "launcherPath").map(str::to_owned) }
}

/// Registers the channels. Returns the manager (the app hands it to dolphin/games' setup as its `GamesMods`).
pub fn setup(registry: &mut Registry, events: Events, deps: ModsSetup) -> ModsManager {
    let ModsSetup { settings, dolphin, dolphin_setup, accounts, open_path, base } = deps;
    let ds = dolphin_setup.clone();
    let tool_path: crate::mods_manager::ToolPathFn = Arc::new(move || {
        let ds = ds.clone();
        async move {
            // DolphinTool runs from the bundled Dolphin's install folder (as for the game assets).
            ds.bundled_dolphin_ready().await?;
            ds.dolphin_tool_path()
        }
        .boxed()
    });
    let mut options = match base {
        Some(mut base) => {
            base.tool_path = tool_path;
            base
        }
        None => ModsManagerOptions::new(tool_path),
    };
    let a = accounts.clone();
    options.lookup_room = Some(Arc::new(move |uid, code| {
        let call = a.mod_room(&uid, &code);
        async move {
            match call.await {
                Ok(room) => Ok(Some(room)),
                Err(err) if err.code == "unknown_room" => Ok(None),
                Err(err) if err.code == "pplus_room" => Err(ModsError::named(PPLUS_ROOM_ERROR, err.message)),
                Err(err) => Err(ModsError::new(err.message)),
            }
        }
        .boxed()
    }));
    options.listings = Some(Arc::new(ListingStore(accounts.clone())));
    // Lobbies' saves (room_save.rs).
    options.room_saves = Some(Arc::new(SaveStore(accounts.clone())));
    let mods = ModsManager::new(settings, dolphin.clone(), options);
    // A search waiting alone reads the public rooms itself (mods_manager findSearchToJoin).
    let a = accounts.clone();
    mods.set_room_list(Arc::new(move |uid| {
        let call = a.rooms(&uid);
        async move {
            let rooms = call.await.map_err(|err| ModsError::new(err.message))?;
            Ok(match rooms.get("modRooms") {
                Some(Value::Array(list)) => list.clone(),
                _ => Vec::new(),
            })
        }
        .boxed()
    }));
    let e = events.clone();
    mods.on_event(move |event| e.emit(MODS_EVENT, event));
    // Games hashed by an older launcher, or whose files changed: hashed again for the room list.
    tokio::spawn(mods.rehash_changed());
    // Games added before the launcher told plugin games by their card: which one each is (Home's colour and queues).
    let m = mods.clone();
    tokio::spawn(async move {
        if let Err(err) = m.identify_plus_families().await {
            LOG.warn(format!("identifying the plugin games: {err}"));
        }
    });
    tokio::spawn(mods.refresh_built_in());
    // Games added before room codes start with the ones on in the player's own Dolphin.
    let m = mods.clone();
    tokio::spawn(async move { m.seed_codes().await });

    // Brawl Online's own P+ follows the Brawl disc and P+'s install (the tab asks again when either changes).
    // Each endpoint takes its payload as the page sent it, whatever it is (payload.rs): read as the
    // handler's destructuring and the manager's code read it, and after an answer, written for
    // the wrapper's hash (a BigInt in it fails the call).
    let m = mods.clone();
    registry.handle_wire(MODS_GET_STATE, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            m.refresh_built_in().await;
            Ok(js::hashed(&p, m.get_state())?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_ADD_BUILD, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let input = js::destructure(&p, "input")?;
            Ok(js::hashed(&p, json!({ "build": m.add_build_js(&input).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_UPDATE_BUILD, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, json!({ "build": m.update_build_js(&id, &js::prop(&p, "input")).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_REMOVE_BUILD, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            m.remove_build(&id).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_HASH_BUILD, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, json!({ "build": m.hash_build(&id).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_INSPECT_FOLDER, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let folder = js::destructure(&p, "folder")?;
            // (folder_import's `path.join` refuses a folder that is no text.)
            let folder = js::path_text("path", &folder)?;
            Ok(js::hashed(&p, json!({ "parts": m.inspect_folder(folder).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_HOST, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let build_id = js::id_arg(&js::read(&p, "buildId")?);
            // A tournament set's room (`tournament: { key, codes }`, tournaments.md §19.5): its key is checked by host.
            let tournament = match js::prop(&p, "tournament") {
                t if js::falsy(&t) => None,
                t => Some(ModsHostSet { key: js::string_of(&js::prop(&t, "key")), codes: js::prop(&t, "codes").to_wire() }),
            };
            let options = ModsHostOptions {
                build_id,
                public: false,
                uid: uid_arg(&js::prop(&p, "uid")),
                search: flag_arg(&js::prop(&p, "search")),
                tournament,
                disc_only: flag_arg(&js::prop(&p, "discOnly")),
            };
            m.host_js(options, &js::prop(&p, "public")).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_HOST_SET, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let key = js::string_of(&js::read(&p, "key")?);
            let game = js::prop(&p, "game").to_wire();
            Ok(js::hashed(&p, m.host_set(uid_arg(&js::prop(&p, "uid")), key, &game).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CHECK_GAMES, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let build: ModRoomBuild = serde_json::from_value(ppo_ipc::js::plain(js::read(&p, "build")?.to_wire()))
                .map_err(|_| ModsError::new("That is not a game of Other Games."))?;
            m.check_games(&build).await;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_EVENT_GAME, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, m.event_game(&id).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_PLAY_OFFLINE, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "buildId")?);
            m.play_offline(&id).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_JOIN, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let options = join_options(&p)?;
            Ok(js::hashed(&p, m.join(options).await?)?)
        }
    });

    // Configured builds for DolphinManager when playing/rendering replays of a supported mod (the catalog's first).
    // Only the games the launcher downloaded: online play writes into their one card (ppo-dolphin-install's sd_card_in_place.rs), and
    // a card the player added (their own REX, updated as its makers go) is theirs.
    let downloaded: Arc<dyn Fn() -> Vec<Obj> + Send + Sync> = {
        let (m, d) = (mods.clone(), dolphin.clone());
        Arc::new(move || {
            catalog_games_first(&m.builds(), |b: &Obj| text(b, "catalogId")).into_iter().filter(|b| d.is_downloaded_card(text(b, "sdPath"))).collect()
        })
    };
    let dl = downloaded.clone();
    dolphin_setup.set_mod_builds(Arc::new(move || dl().into_iter().map(Value::Object).collect()));
    // A supported mod of Project+ in the P+ online flow (plus_family.rs).
    let build_of = {
        let m = mods.clone();
        move |id: &str| -> IpcResult<Obj> {
            m.builds().into_iter().find(|b| text(b, "id") == Some(id)).ok_or_else(|| IpcError::new("That game is no longer in the list."))
        }
    };
    let (bo, d) = (build_of.clone(), dolphin.clone());
    registry.handle_wire(MODS_ONLINE_BUILD_OF, move |raw: Value| {
        let (bo, d) = (bo.clone(), d.clone());
        async move {
            let p = js::of(&raw);
            let build = bo(&js::id_arg(&js::destructure(&p, "id")?))?;
            if truthy(build.get("missing")) || !d.is_downloaded_card(text(&build, "sdPath")) {
                return Ok(js::hashed(&p, json!({ "build": null }))?);
            }
            let boot = d.netplay_launcher_dol()?;
            let card = identify_plus_family_card(&plus_family_game(&build), &boot).await;
            Ok(js::hashed(&p, json!({ "build": card.map(|c| json!({ "id": c.build.id, "name": c.build.name })) }))?)
        }
    });
    let (bo, ds) = (build_of.clone(), dolphin_setup.clone());
    registry.handle_wire(MODS_PLAY_ONLINE, move |raw: Value| {
        let (bo, ds) = (bo.clone(), ds.clone());
        async move {
            let p = js::of(&raw);
            let build = bo(&js::id_arg(&js::destructure(&p, "id")?))?;
            Ok(js::hashed(&p, ds.launch_plus_family_dolphin(Value::Object(build)).await?)?)
        }
    });
    // The game the client is switched to (the logo's menu): the first of the downloaded games whose card
    // is a supported release of it (never a copy the player added: one card per game, theirs is theirs), and its
    // catalog game's newest release (online_release.rs). None: Play downloads it, or its update (use_play.ts),
    // and a switch to it does (online_game_sync.tsx). A game id that is no text is no catalog game's and no card's.
    let online_game_build: Arc<dyn Fn(String) -> BoxFuture<'static, IpcResult<Option<Obj>>> + Send + Sync> = {
        let (m, d, dl) = (mods.clone(), dolphin.clone(), downloaded.clone());
        Arc::new(move |game_id: String| {
            let (m, d, dl) = (m.clone(), d.clone(), dl.clone());
            async move {
                let source = ppo_common::online_games::build_catalog_release(&game_id);
                // (mm's older releases are set ones, `catalogRelease`: kept for their replays, never the newest)
                let newest = match (&source, m.catalog_newest()) {
                    (Some(source), Some(hook)) if source.release.is_none() => {
                        hook(source.catalog_id.clone()).await.ok().flatten().map(|n| CatalogNewest { release: n.release, older_roots: n.older_roots })
                    }
                    _ => None,
                };
                for build in dl() {
                    if truthy(build.get("missing")) {
                        continue;
                    }
                    let boot = d.netplay_launcher_dol()?;
                    let card = identify_plus_family_card(&plus_family_game(&build), &boot).await;
                    if card.is_some_and(|c| c.build.id == game_id)
                        && source.as_ref().is_none_or(|s| on_newest_release(&typed(&build), &s.catalog_id, newest.as_ref()))
                    {
                        return Ok(Some(build));
                    }
                }
                Ok(None)
            }
            .boxed()
        })
    };
    let (og, ds) = (online_game_build.clone(), dolphin_setup.clone());
    registry.handle_wire(MODS_PLAY_ONLINE_GAME, move |raw: Value| {
        let (og, ds) = (og.clone(), ds.clone());
        async move {
            let p = js::of(&raw);
            let game_id = js::id_arg(&js::destructure(&p, "gameId")?);
            let answer = match og(game_id).await? {
                Some(build) => ds.launch_plus_family_dolphin(Value::Object(build)).await?,
                None => json!({ "status": "notSetUp" }),
            };
            Ok(js::hashed(&p, answer)?)
        }
    });
    let og = online_game_build.clone();
    registry.handle_wire(MODS_HAS_ONLINE_GAME, move |raw: Value| {
        let og = og.clone();
        async move {
            let p = js::of(&raw);
            let game_id = js::id_arg(&js::destructure(&p, "gameId")?);
            Ok(js::hashed(&p, json!({ "has": og(game_id).await?.is_some() }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_JOIN_BY_CODE, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let code = code_arg(&js::read(&p, "code")?)?;
            // (The accounts manager is asked with the uid's text.)
            let options = ModsJoinByCodeOptions { uid: js::string_of(&js::prop(&p, "uid")), code };
            Ok(js::hashed(&p, m.join_by_code(options).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_SET_ROOM_GAME, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            // (`games[roomHash]`: the key is the value's text.)
            let room_hash = js::string_of(&js::destructure(&p, "roomHash")?);
            let build_id = match js::prop(&p, "buildId") {
                JsValue::Null => None,
                other => Some(js::id_arg(&other)),
            };
            m.set_room_game(&room_hash, build_id.as_deref()).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CHECK_ROOM_CARDS, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            // (`for (const id of options.buildIds)`, once the tool's path is known: an id that is no
            // text is no game's, a text's characters are ids; the bundle names the options `e`.)
            let build_ids = js::read(&p, "buildIds").and_then(|ids| match ids {
                JsValue::Array(items) => Ok(items.iter().map(js::id_arg).collect()),
                JsValue::String(s) => Ok(s.chars().map(String::from).collect()),
                ref other if js_payload::tag(other) == Some("stringObject") => {
                    Ok(string_of_wrapped(other).chars().map(String::from).collect())
                }
                _ => Err(js::type_error("e.buildIds is not iterable")),
            });
            let (uid, root) = (js::string_of(&js::prop(&p, "uid")), js::string_of(&js::prop(&p, "roomRoot")));
            Ok(js::hashed(&p, json!({ "checks": m.check_room_cards_js(uid, root, build_ids).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_REQUEST, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let request = js::destructure(&p, "request")?;
            // (No room: refused before the request is read. A request of another shape than
            // ModRoomRequest's to a room is refused here with the registry's text: README.md.)
            if !m.get_state().running {
                return Err(ModsError::new("No Brawl Mods room is open.").into());
            }
            let request: ModRoomRequest = serde_json::from_value(request.to_plain())
                .map_err(|err| IpcError::new(format!("mods_request: the payload is not what the endpoint takes: {err}")))?;
            m.request(request).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_SET_CONTROLLER, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            m.set_controller_js(&js::destructure(&p, "controller")?).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_REFRESH_CONTROLLERS, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            m.refresh_controllers().await;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_DISMISS_ERROR, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            m.dismiss_error();
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CONFIGURE_CONTROLLERS, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            m.configure_controllers().await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CHECK_FILES, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, m.check_files(&id).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_SAVE_INFO, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, json!({ "save": m.save_info(&id).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CARD_CODESETS, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let sd_path = js::destructure(&p, "sdPath")?;
            Ok(js::hashed(&p, json!({ "sets": m.card_codesets_js(&sd_path, &js::prop(&p, "discPath")).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_CODE_LISTS, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, m.code_lists(&id).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_SET_CODES, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, json!({ "codes": m.set_codes_js(&id, &js::prop(&p, "codes")).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_DATABASE_CODES, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, json!({ "codes": m.database_codes(&id).await? }))?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_IMPORT_SAVE, move |raw: Value| {
        let m = m.clone();
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            Ok(js::hashed(&p, m.import_save_js(&id, &js::prop(&p, "source")).await?)?)
        }
    });
    let m = mods.clone();
    registry.handle_wire(MODS_OPEN_SAVE_FOLDER, move |raw: Value| {
        let (m, open_path) = (m.clone(), open_path.clone());
        async move {
            let p = js::of(&raw);
            let id = js::id_arg(&js::destructure(&p, "id")?);
            let error = open_path(m.save_folder(&id).await?).await;
            if !error.is_empty() {
                return Err(IpcError::new(error));
            }
            Ok(js::hashed(&p, Success::OK)?)
        }
    });
    mods
}
