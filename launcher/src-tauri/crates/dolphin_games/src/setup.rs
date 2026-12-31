//! The games store, its endpoints, and the games manager told what is on this computer.
//!
//! What the store needs of the Dolphin manager and the mods manager is the `GamesDolphin` and
//! `GamesMods` traits; opening a folder in the system's file manager is `open_path`.

use crate::games::{CatalogNewest, Games, GamesOptions, GAMES_FOLDER};
use crate::ipc::*;
use crate::types::{InstalledGame, KeptRelease};
use crate::{GamesError, GamesResult};
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_common::test_mode::read_test_mode;
use ppo_core::Scope;
use crate::payload as js;
use ppo_common::js_value::JsValue;
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("dolphin/games");

/// Where the catalog is, beside the launcher's other downloads on the site.
pub fn catalog_url_for(site: &str) -> String {
    format!("{}/downloads/games/catalog.json", site.trim_end_matches('/'))
}

/// A mod's catalog game's newest release (`mods.catalogNewest`).
pub type CatalogNewestHook = Arc<dyn Fn(String) -> BoxFuture<'static, Option<CatalogNewest>> + Send + Sync>;
/// The older releases kept for replays (`dolphinManager.gameReleases`).
pub type GameReleasesHook = Arc<dyn Fn() -> BoxFuture<'static, GamesResult<Vec<KeptRelease>>> + Send + Sync>;

/// What the games store needs of the Dolphin manager.
pub trait GamesDolphin: Send + Sync {
    /// The netplay Dolphin's folder: the games are kept in its `games` folder.
    fn netplay_folder(&self) -> String;
    /// The catalog game a room plays now, if any.
    fn running_catalog_id(&self) -> Option<String>;
    /// Gives the manager the older releases kept for replays.
    fn set_game_releases(&self, hook: GameReleasesHook);
    /// The Dolphin manager's card migration, awaited before the games are told to the mods
    /// manager; its error as `String(err)`.
    fn start_card_migration(&self) -> BoxFuture<'static, Result<(), String>>;
}

/// What the games store needs of the mods manager.
pub trait GamesMods: Send + Sync {
    /// The catalog games on this computer (and the one just removed, if any).
    fn set_catalog_games(&self, list: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, GamesResult<()>>;
    /// The player's own cards of a game (by its card root and its launcher's sha256).
    fn player_cards_of(&self, card_root: Option<String>, launcher_sha256: Option<String>) -> BoxFuture<'static, GamesResult<Vec<String>>>;
    /// The catalog game a mod plays now, if any.
    fn running_catalog_id(&self) -> Option<String>;
    /// Gives the manager a catalog game's newest release.
    fn set_catalog_newest(&self, hook: CatalogNewestHook);
}

/// What the games store's setup takes from the app and the process.
pub struct GamesSetup {
    pub dolphin: Arc<dyn GamesDolphin>,
    pub mods: Arc<dyn GamesMods>,
    /// The site the launcher's services are on (staging's, in staging).
    pub site: String,
    /// `shell.openPath(path)`: "" when it opened, else the error text.
    pub open_path: Arc<dyn Fn(String) -> BoxFuture<'static, String> + Send + Sync>,
    /// `process.env`
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// `app.isPackaged`
    pub is_packaged: bool,
    /// The store's other options (tests: `fetch`); `root`, `catalogUrl` and the callbacks are set here.
    pub base: Option<GamesOptions>,
}

/// The store of the game files' folder now (`games()`): one store per folder.
#[derive(Clone)]
pub struct GamesHandle {
    inner: Arc<HandleInner>,
}

struct HandleInner {
    dolphin: Arc<dyn GamesDolphin>,
    mods: Arc<dyn GamesMods>,
    catalog_url: String,
    events: Events,
    base: Option<GamesOptions>,
    store: Mutex<Option<(String, Games)>>,
}

impl GamesHandle {
    /// Where the catalog is; the store's other files are beside it.
    pub fn catalog_url(&self) -> &str {
        &self.inner.catalog_url
    }

    pub fn games(&self) -> Games {
        let i = &self.inner;
        let now = node_path::join(&[&i.dolphin.netplay_folder(), GAMES_FOLDER]);
        let mut store = i.store.lock().unwrap();
        if let Some((root, games)) = store.as_ref() {
            if *root == now {
                return games.clone();
            }
        }
        let mut options = i.base.clone().unwrap_or_else(|| GamesOptions::new(String::new, String::new()));
        let r = now.clone();
        options.root = Arc::new(move || r.clone());
        options.catalog_url = i.catalog_url.clone();
        if options.free_bytes.is_none() {
            options.free_bytes = Some(Arc::new(|folder| ppo_dolphin_install::disk_space::free_disk_bytes_boxed(&folder)));
        }
        // warn: main.log keeps warn and up in packaged builds; installs, updates and failures belong in bug reports.
        options.log = Some(Arc::new(|message| LOG.warn(message)));
        let events = i.events.clone();
        options.on_change = Some(Arc::new(move |state| events.emit(GAMES_STATE, state)));
        let mods = i.mods.clone();
        options.on_installed = Some(Arc::new(move |list, removed| mods.set_catalog_games(list, removed)));
        // The player's own copies of a game are where its download copies from (bug #670), never the game itself.
        let mods = i.mods.clone();
        options.player_cards = Some(Arc::new(move |game| mods.player_cards_of(game.card.root.clone(), game.launcher.as_ref().map(|l| l.sha256.clone()))));
        let games = Games::new(options);
        *store = Some((now, games.clone()));
        games
    }

    /// The app calls this once it is ready: the card migration, then the games here told to the
    /// mods manager, then the saves of games installed before the catalog had them. Until then none
    /// of it runs; it returns at once.
    pub fn when_ready(&self) {
        let h = self.clone();
        let (dolphin, mods) = (self.inner.dolphin.clone(), self.inner.mods.clone());
        tokio::spawn(async move {
            let ready: Result<(), String> = async {
                // One SD card per game first (a game that was the player's own copy is not whole after it).
                dolphin.start_card_migration().await?;
                mods.set_catalog_games(h.games().installed().await, None).await.map_err(|e| e.js_string())?;
                // Games installed before the catalog had their save get it.
                let games = h.games();
                tokio::spawn(async move {
                    if let Err(err) = games.fetch_saves().await {
                        LOG.warn(format!("the games' saves could not be downloaded: {err}"));
                    }
                });
                Ok(())
            }
            .await;
            if let Err(err) = ready {
                LOG.warn(format!("the downloaded games could not be listed: {err}"));
            }
        });
    }
}

/// `runningCatalogId() === id`: none is null.
fn running_is(running: Option<String>, id: &JsValue) -> bool {
    match (running, id) {
        (None, JsValue::Null) => true,
        (Some(running), JsValue::String(id)) => running == *id,
        _ => false,
    }
}

/// A game's id past the `/^[a-z0-9][a-z0-9-]*$/` test (of its text), for `path.join`: one that is no
/// text is refused there.
fn game_id(id: &JsValue) -> IpcResult<&str> {
    if !crate::catalog::is_game_id(&js::string_of(id)) {
        return Err(IpcError::new("Not a game."));
    }
    Ok(js::path_text("path", id)?)
}

/// `{ ok: true, state } | { ok: false, cancelled, message }`
fn install_answer(result: GamesResult<crate::types::GamesState>) -> Value {
    match result {
        Ok(state) => json!({ "ok": true, "state": state }),
        Err(err) => json!({ "ok": false, "cancelled": err.is_cancelled(), "message": err.message }),
    }
}

/// Registers the games store's endpoints and hooks; the app calls [`GamesHandle::when_ready`] once
/// it is ready.
pub fn setup(registry: &mut Registry, events: Events, deps: GamesSetup) -> GamesHandle {
    let GamesSetup { dolphin, mods, site, open_path, env, is_packaged, base } = deps;
    let test_active = read_test_mode(&|k| env(k), is_packaged).map(|t| t.active).unwrap_or(false);
    // Another catalog, to try a store before it is published (`PPO_GAMES_CATALOG=http://127.0.0.1:8787/catalog.json`).
    let catalog_url = env("PPO_GAMES_CATALOG")
        .map(|v| ppo_common::js::trim(&v).to_owned())
        .filter(|v| test_active && !v.is_empty())
        .unwrap_or_else(|| catalog_url_for(&site));
    let handle = GamesHandle { inner: Arc::new(HandleInner { dolphin: dolphin.clone(), mods: mods.clone(), catalog_url, events, base, store: Mutex::new(None) }) };

    // Replays of an older release play on it where it is kept (`Games::releases`).
    let h = handle.clone();
    dolphin.set_game_releases(Arc::new(move || {
        let games = h.games();
        Box::pin(async move { games.releases(None).await })
    }));
    // A mod plays online on its catalog game's newest release.
    let h = handle.clone();
    mods.set_catalog_newest(Arc::new(move |id| {
        let games = h.games();
        Box::pin(async move { games.newest_release(&id).await })
    }));
    // The games already here are in the list before the page is opened: `GamesHandle::when_ready`,
    // which the app calls once it is ready.

    // Each endpoint takes its payload as the page sent it, whatever it is (payload.rs): read as the
    // handler's destructuring and the games manager read it, and after an answer, written for
    // the endpoints' hash (a BigInt in it fails the call).
    let (h, m) = (handle.clone(), mods.clone());
    registry.handle_wire(GAMES_GET_STATE, move |raw: Value| {
        let (h, m) = (h.clone(), m.clone());
        async move {
            let p = js::of(&raw);
            let refresh = !js::falsy(&js::destructure(&p, "refresh")?);
            let state = h.games().state(refresh).await?;
            if refresh {
                // The page opened: files deleted since are seen (the games manager's list says they are missing).
                let games = h.games();
                tokio::spawn(async move {
                    let list = games.installed().await;
                    if let Err(err) = m.set_catalog_games(list, None).await {
                        LOG.warn(format!("the downloaded games could not be listed: {err}"));
                    }
                });
            }
            Ok(js::hashed(&p, serde_json::to_value(state)?)?)
        }
    });

    let (h, d, m) = (handle.clone(), dolphin.clone(), mods.clone());
    registry.handle_wire(GAMES_INSTALL, move |raw: Value| {
        let (h, d, m) = (h.clone(), d.clone(), m.clone());
        async move {
            let p = js::of(&raw);
            let id = js::destructure(&p, "id")?;
            // Its files are open in Dolphin while a room or online mod plays it.
            if running_is(m.running_catalog_id(), &id) || running_is(d.running_catalog_id(), &id) {
                return Ok(js::hashed(&p, install_answer(Err(GamesError::error("Close the game first."))))?);
            }
            // (The queue keeps the id as it came: the state lists a number as a number.)
            let text = js::string_of(&id);
            Ok(js::hashed(&p, install_answer(h.games().install_as(&text, id).await))?)
        }
    });

    let h = handle.clone();
    registry.handle_wire(GAMES_INSTALL_RELEASE, move |raw: Value| {
        let h = h.clone();
        async move {
            let p = js::of(&raw);
            let id = js::string_of(&js::destructure(&p, "id")?);
            // (`reason` as the page sent it; absent is undefined: "replay")
            let reason = match js::prop(&p, "reason") {
                JsValue::Undefined => None,
                other => Some(other.to_plain()),
            };
            let answer = install_answer(h.games().install_release(&id, &js::string_of(&js::prop(&p, "release")), reason).await);
            Ok(js::hashed(&p, answer)?)
        }
    });

    let h = handle.clone();
    registry.handle_wire(GAMES_CANCEL, move |raw: Value| {
        let h = h.clone();
        async move {
            let p = js::of(&raw);
            h.games().cancel();
            Ok(js::hashed(&p, Success::OK)?)
        }
    });

    let (h, d, m) = (handle.clone(), dolphin.clone(), mods.clone());
    registry.handle_wire(GAMES_REMOVE, move |raw: Value| {
        let (h, d, m) = (h.clone(), d.clone(), m.clone());
        async move {
            let p = js::of(&raw);
            let id = js::destructure(&p, "id")?;
            if running_is(m.running_catalog_id(), &id) || running_is(d.running_catalog_id(), &id) {
                return Err(IpcError::new("Close the game first."));
            }
            h.games().remove(game_id(&id)?).await?;
            Ok(js::hashed(&p, Success::OK)?)
        }
    });

    let h = handle.clone();
    registry.handle_wire(GAMES_REMOVE_RELEASE, move |raw: Value| {
        let h = h.clone();
        async move {
            let p = js::of(&raw);
            let id = js::destructure(&p, "id")?;
            let release = js::prop(&p, "release");
            if !crate::catalog::is_game_id(&js::string_of(&id)) {
                return Err(IpcError::new("Not a game."));
            }
            // (`this.job?.id === id && this.job.release === release`: with no download running, an
            // undefined id passes the first half and the second reads null's `release`.)
            if id.is_undefined() && !h.games().busy(None) {
                return Err(js::type_error("Cannot read properties of null (reading 'release')"));
            }
            let id = game_id(&id)?;
            // (a replay plays on a copy of its card, _preparePlusFamilySdCard: nothing of it is open)
            if let JsValue::String(release) = &release {
                h.games().remove_release(id, release).await?;
            }
            Ok(js::hashed(&p, Success::OK)?)
        }
    });

    let h = handle.clone();
    registry.handle_wire(GAMES_ON_DISK, move |raw: Value| {
        let h = h.clone();
        async move {
            let p = js::of(&raw);
            Ok(js::hashed(&p, h.games().on_disk().await?)?)
        }
    });

    let h = handle.clone();
    registry.handle_wire(GAMES_OPEN_FOLDER, move |raw: Value| {
        let (h, open_path) = (h.clone(), open_path.clone());
        async move {
            let p = js::of(&raw);
            let id = js::destructure(&p, "id")?;
            if !crate::catalog::is_game_id(&js::string_of(&id)) {
                return Err(IpcError::new("Not a game."));
            }
            let error = open_path(h.games().folder(game_id(&id)?)).await;
            if !error.is_empty() {
                return Err(IpcError::new(error));
            }
            Ok(js::hashed(&p, Success::OK)?)
        }
    });

    handle
}
