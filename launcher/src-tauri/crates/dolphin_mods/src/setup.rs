//! The port of `mods/setup.ts` (`setupModsIpc`): the mods manager made with the accounts server's
//! rooms, card listings and room saves, its start-up jobs, its events to the page, and a handler for
//! each channel of ipc.rs. The Dolphin manager and the accounts manager are traits here (see
//! PORT_NOTES.md, "Needs from others"); what the page gets is the original's.

use std::sync::Arc;

use futures::future::{BoxFuture, FutureExt};
use ppo_common::node_error::NodeError;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::ipc::*;
use crate::mods_manager::{ModBuildPatch, ModsDolphin, ModsError, ModsManager, ModsManagerOptions, ModsResult, ModsSettings, Obj};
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

/// What setup.ts calls of the AccountsManager.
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

/// What setup.ts calls of the DolphinManager beyond what the manager does (`ModsDolphin`).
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

/// What `setupModsIpc` took, and what it used of Electron.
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

#[derive(Deserialize)]
struct IdPayload {
    id: String,
}

#[derive(Deserialize)]
struct AddBuildPayload {
    input: ModBuildInput,
}

#[derive(Deserialize)]
struct UpdateBuildPayload {
    id: String,
    input: ModBuildPatch,
}

#[derive(Deserialize)]
struct FolderPayload {
    folder: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildIdPayload {
    build_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameIdPayload {
    game_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoomGamePayload {
    room_hash: String,
    build_id: Option<String>,
}

#[derive(Deserialize)]
struct RequestPayload {
    request: ModRoomRequest,
}

#[derive(Deserialize)]
struct ControllerPayload {
    controller: ModsController,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CardCodesetsPayload {
    sd_path: String,
    disc_path: String,
}

#[derive(Deserialize)]
struct ImportSavePayload {
    id: String,
    source: String,
}

#[derive(Deserialize)]
struct SetCodesPayload {
    id: String,
    codes: ModBuildCodes,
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

/// setup.ts. Returns the manager (the app hands it to dolphin/games' setup as its `GamesMods`).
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
    let m = mods.clone();
    registry.handle(MODS_GET_STATE, move |_: Value| {
        let m = m.clone();
        async move {
            m.refresh_built_in().await;
            Ok(m.get_state())
        }
    });
    let m = mods.clone();
    registry.handle(MODS_ADD_BUILD, move |p: AddBuildPayload| {
        let m = m.clone();
        async move { Ok(json!({ "build": m.add_build(p.input).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_UPDATE_BUILD, move |p: UpdateBuildPayload| {
        let m = m.clone();
        async move { Ok(json!({ "build": m.update_build(&p.id, p.input).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_REMOVE_BUILD, move |p: IdPayload| {
        let m = m.clone();
        async move {
            m.remove_build(&p.id).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_HASH_BUILD, move |p: IdPayload| {
        let m = m.clone();
        async move { Ok(json!({ "build": m.hash_build(&p.id).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_INSPECT_FOLDER, move |p: FolderPayload| {
        let m = m.clone();
        async move { Ok(json!({ "parts": m.inspect_folder(&p.folder).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_HOST, move |options: ModsHostOptions| {
        let m = m.clone();
        async move {
            m.host(options).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_PLAY_OFFLINE, move |p: BuildIdPayload| {
        let m = m.clone();
        async move {
            m.play_offline(&p.build_id).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_JOIN, move |options: ModsJoinOptions| {
        let m = m.clone();
        async move { Ok(m.join(options).await?) }
    });

    // Configured builds for DolphinManager when playing/rendering replays of a supported mod (the catalog's first).
    // Only the games the launcher downloaded: online play writes into their one card (install/sd_card_in_place.ts), and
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
    registry.handle(MODS_ONLINE_BUILD_OF, move |p: IdPayload| {
        let (bo, d) = (bo.clone(), d.clone());
        async move {
            let build = bo(&p.id)?;
            if truthy(build.get("missing")) || !d.is_downloaded_card(text(&build, "sdPath")) {
                return Ok(json!({ "build": null }));
            }
            let boot = d.netplay_launcher_dol()?;
            let card = identify_plus_family_card(&plus_family_game(&build), &boot).await;
            Ok(json!({ "build": card.map(|c| json!({ "id": c.build.id, "name": c.build.name })) }))
        }
    });
    let (bo, ds) = (build_of.clone(), dolphin_setup.clone());
    registry.handle(MODS_PLAY_ONLINE, move |p: IdPayload| {
        let (bo, ds) = (bo.clone(), ds.clone());
        async move {
            let build = bo(&p.id)?;
            Ok(ds.launch_plus_family_dolphin(Value::Object(build)).await?)
        }
    });
    // The game the client is switched to (the logo's menu): the first of the downloaded games whose card
    // is a supported release of it (never a copy the player added: one card per game, theirs is theirs), and its
    // catalog game's newest release (online_release.rs). None: Play downloads it, or its update (use_play.ts),
    // and a switch to it does (online_game_sync.tsx).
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
    registry.handle(MODS_PLAY_ONLINE_GAME, move |p: GameIdPayload| {
        let (og, ds) = (og.clone(), ds.clone());
        async move {
            match og(p.game_id).await? {
                Some(build) => Ok(ds.launch_plus_family_dolphin(Value::Object(build)).await?),
                None => Ok(json!({ "status": "notSetUp" })),
            }
        }
    });
    let og = online_game_build.clone();
    registry.handle(MODS_HAS_ONLINE_GAME, move |p: GameIdPayload| {
        let og = og.clone();
        async move { Ok(json!({ "has": og(p.game_id).await?.is_some() })) }
    });
    let m = mods.clone();
    registry.handle(MODS_JOIN_BY_CODE, move |options: ModsJoinByCodeOptions| {
        let m = m.clone();
        async move { Ok(m.join_by_code(options).await?) }
    });
    let m = mods.clone();
    registry.handle(MODS_SET_ROOM_GAME, move |p: RoomGamePayload| {
        let m = m.clone();
        async move {
            m.set_room_game(&p.room_hash, p.build_id.as_deref()).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_CHECK_ROOM_CARDS, move |options: ModsRoomCardsOptions| {
        let m = m.clone();
        async move { Ok(json!({ "checks": m.check_room_cards(options).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_REQUEST, move |p: RequestPayload| {
        let m = m.clone();
        async move {
            m.request(p.request).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_SET_CONTROLLER, move |p: ControllerPayload| {
        let m = m.clone();
        async move {
            m.set_controller(p.controller).await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_REFRESH_CONTROLLERS, move |_: Value| {
        let m = m.clone();
        async move {
            m.refresh_controllers().await;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_DISMISS_ERROR, move |_: Value| {
        let m = m.clone();
        async move {
            m.dismiss_error();
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_CONFIGURE_CONTROLLERS, move |_: Value| {
        let m = m.clone();
        async move {
            m.configure_controllers().await?;
            Ok(Success::OK)
        }
    });
    let m = mods.clone();
    registry.handle(MODS_CHECK_FILES, move |p: IdPayload| {
        let m = m.clone();
        async move { Ok(m.check_files(&p.id).await?) }
    });
    let m = mods.clone();
    registry.handle(MODS_SAVE_INFO, move |p: IdPayload| {
        let m = m.clone();
        async move { Ok(json!({ "save": m.save_info(&p.id).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_CARD_CODESETS, move |p: CardCodesetsPayload| {
        let m = m.clone();
        async move { Ok(json!({ "sets": m.card_codesets(&p.sd_path, &p.disc_path).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_CODE_LISTS, move |p: IdPayload| {
        let m = m.clone();
        async move { Ok(m.code_lists(&p.id).await?) }
    });
    let m = mods.clone();
    registry.handle(MODS_SET_CODES, move |p: SetCodesPayload| {
        let m = m.clone();
        async move { Ok(json!({ "codes": m.set_codes(&p.id, p.codes).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_DATABASE_CODES, move |p: IdPayload| {
        let m = m.clone();
        async move { Ok(json!({ "codes": m.database_codes(&p.id).await? })) }
    });
    let m = mods.clone();
    registry.handle(MODS_IMPORT_SAVE, move |p: ImportSavePayload| {
        let m = m.clone();
        async move { Ok(m.import_save(&p.id, &p.source).await?) }
    });
    let m = mods.clone();
    registry.handle(MODS_OPEN_SAVE_FOLDER, move |p: IdPayload| {
        let (m, open_path) = (m.clone(), open_path.clone());
        async move {
            let error = open_path(m.save_folder(&p.id).await?).await;
            if !error.is_empty() {
                return Err(IpcError::new(error));
            }
            Ok(Success::OK)
        }
    });
    mods
}
