//! Where the asset cache is, where the look comes from right now, when it is made again, and the
//! module's endpoints.
//!
//! The settings manager, the Dolphin manager and the app are taken as closures and a trait
//! ([`GameAssetsSetup`]). What they call back (a listener for the `isoPath` setting, one for the
//! Dolphin events, `dolphinManager.projectPlusLook`) and the `game-asset://` handler are methods of
//! [`GameAssets`]: the caller hands each on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures::future::{BoxFuture, FutureExt};
use ppo_brawl_assets::extract::{keep_sd_files, KeepSdFilesOptions};
use ppo_brawl_assets::node_path::join;
use ppo_common::types::IsoValidity;
use ppo_core::Scope;
use ppo_dolphin_base::types::{DolphinEvent, DolphinLaunchType};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use ppo_common::js_payload;
use ppo_ipc::{Events, IpcError, IpcResult, Registry};
use serde_json::Value;

use crate::extractor::{disc_input, extract_game_assets, fill_missing_game_assets, game_assets_need_fill, thrown};
use crate::game_assets_manager::{source_resolver, DiscSource, GameAssetsManager, Sources};
use crate::game_character_icons::GameCharacterIcons;
use crate::game_stage_icons::{string_of, FindCard, GameStageIcons};
use ppo_common::js_value::JsValue;
use crate::ipc::*;
use crate::js;
use crate::protocol::{self, Answer};

const LOG: Scope = Scope::new("game_assets");

/// What this module uses of the `DolphinManager`.
pub trait DolphinManagerForGameAssets: Send + Sync {
    /// `dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).sdCardImage`.
    fn netplay_sd_card_image(&self) -> String;
    /// `dolphinManager.getInstallation(DolphinLaunchType.NETPLAY).ensureUserFolder()`.
    fn ensure_netplay_user_folder(&self) -> BoxFuture<'static, DolphinResult<()>>;
    /// `dolphinManager.bundledDolphinReady()`: resolves once the bundled Dolphin (and its
    /// DolphinTool) is installed.
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>>;
    /// `dolphinManager.dolphinToolPath()`.
    fn dolphin_tool_path(&self) -> String;
}

/// `process.env[name]` of this process.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// What the module is set up with from the rest of the launcher.
pub struct GameAssetsSetup {
    /// Whether the launcher runs as installed (not from a development build).
    pub is_packaged: bool,
    /// `process.cwd()`.
    pub cwd: String,
    /// `app.getPath("userData")`.
    pub user_data: String,
    /// `process.env[name]` ([`process_env`] in the launcher), asked for `PPO_ASSET_CACHE`,
    /// `PPO_USER_DATA_DIR` and `PPO_DISC_FOLDER`.
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// `app.whenReady()`.
    pub when_ready: BoxFuture<'static, ()>,
    /// `settingsManager.get().settings.isoPath` (`None`: null).
    pub iso_path: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub dolphin_manager: Arc<dyn DolphinManagerForGameAssets>,
    /// The launcher's ISO verification, shared with the Settings page: `checkIso(isoPath)`.
    pub check_iso: Arc<dyn Fn(String) -> BoxFuture<'static, IsoValidity> + Send + Sync>,
    /// The player's card of a plugin game other than Project+ (ppo-dolphin-mods), for its stage icons.
    pub find_game_card: FindCard,
}

/// Runtime lookup of an environment variable: its value without the spaces around it, `None` when
/// that is nothing.
fn read_env(env: &(dyn Fn(&str) -> Option<String> + Send + Sync), name: &str) -> Option<String> {
    let value = env(name)?;
    let trimmed = ppo_common::js::trim(&value);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// What the module knows of where it runs.
struct Place {
    is_packaged: bool,
    cwd: String,
    user_data: String,
    env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

impl Place {
    /// Cache location: `PPO_ASSET_CACHE`, else `<launcher repo>/.asset-cache` in development
    /// (gitignored), else `<userData>/game-assets`. The extracted files live in a `theme`
    /// subfolder that is replaced on every extraction. A test instance with its own
    /// `PPO_USER_DATA_DIR` keeps its cache there too, so side-by-side launchers never extract
    /// into the same folder.
    fn cache_root(&self) -> String {
        if let Some(from_env) = read_env(&*self.env, "PPO_ASSET_CACHE") {
            return from_env;
        }
        if !self.is_packaged && read_env(&*self.env, "PPO_USER_DATA_DIR").is_none() {
            return join(&[&self.cwd, ".asset-cache"]);
        }
        join(&[&self.user_data, "game-assets"])
    }

    /// Development shortcut: read the disc files from an already extracted copy instead
    /// of extracting them from the ISO with DolphinTool. `PPO_DISC_FOLDER`, or in
    /// development `<repo>/../game/rev1-extract/DATA/files` if it exists. The ISO must
    /// still be chosen first: until then the launcher shows the plain fallback look.
    fn dev_disc_folder(&self) -> Option<String> {
        if let Some(from_env) = read_env(&*self.env, "PPO_DISC_FOLDER") {
            return Some(from_env);
        }
        if !self.is_packaged {
            let folder = ppo_common::node_path::resolve(&[&self.cwd, "..", "game", "rev1-extract", "DATA", "files"]);
            return js::exists_sync(&folder).then_some(folder);
        }
        None
    }
}

/// A Dolphin manager error as the page reads it: with its class's name (DiskSpaceError) when it has one.
fn of_dolphin(err: DolphinError) -> IpcError {
    err.into()
}

struct Inner {
    place: Place,
    cache_dir: String,
    /// What of P+'s card the look is made from, kept when the player removed Project+ (Settings > Mod Versions): a card
    /// folder SdSource reads as it reads the card (`<cache root>/pplus-card/Project+/pf/...`, about 15 MB).
    kept_card_folder: String,
    /// Whether the last look at the sources (with a disc set) found the P+ SD card.
    sd_card_seen: AtomicBool,
    iso_path: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    dolphin_manager: Arc<dyn DolphinManagerForGameAssets>,
    check_iso: Arc<dyn Fn(String) -> BoxFuture<'static, IsoValidity> + Send + Sync>,
}

impl Inner {
    fn netplay_sd_card(&self) -> String {
        self.dolphin_manager.netplay_sd_card_image()
    }

    /// The disc the look comes from; null when none is set or it is not an accepted Brawl image.
    async fn disc_source(&self) -> IpcResult<Option<DiscSource>> {
        let Some(iso_path) = (self.iso_path)().filter(|path| !path.is_empty() && js::exists_sync(path)) else {
            return Ok(None);
        };
        // Only an accepted Brawl image gets its look on the launcher, and only once it is verified.
        if (self.check_iso)(iso_path.clone()).await != IsoValidity::Valid {
            return Ok(None);
        }
        let folder = self.place.dev_disc_folder();
        match folder {
            Some(path) => Ok(Some(DiscSource::Folder { path })),
            None => {
                // DolphinTool runs from the bundled Dolphin's install folder; after a launcher update the
                // install replaces it, which fails on Windows while DolphinTool runs (2026-10-12).
                self.dolphin_manager.bundled_dolphin_ready().await.map_err(of_dolphin)?;
                Ok(Some(DiscSource::Iso { path: iso_path, dolphin_tool_path: self.dolphin_manager.dolphin_tool_path() }))
            }
        }
    }

    async fn sources(&self) -> IpcResult<Option<Sources>> {
        let Some(disc) = self.disc_source().await? else {
            return Ok(None);
        };
        let sd_raw_path = self.netplay_sd_card();
        let seen = js::exists_sync(&sd_raw_path);
        self.sd_card_seen.store(seen, Ordering::SeqCst);
        let sd = if seen {
            Some(sd_raw_path)
        } else if js::exists_sync(&self.kept_card_folder) {
            Some(self.kept_card_folder.clone())
        } else {
            None
        };
        Ok(Some(Sources { disc, sd_raw_path: sd }))
    }
}

/// The module, and what it gives the settings manager, the Dolphin manager and the scheme handler:
/// the caller hands each on.
#[derive(Clone)]
pub struct GameAssets {
    /// `gameAssetsManager`.
    pub game_assets_manager: Arc<GameAssetsManager>,
    inner: Arc<Inner>,
}

impl GameAssets {
    /// The folder the `game-asset://cache/` addresses are served from (`<cache root>/theme`).
    pub fn cache_dir(&self) -> &str {
        &self.inner.cache_dir
    }

    /// The `game-asset://` scheme's handler: the answer for the address the web view asks for.
    pub fn handle_game_asset_protocol(&self, request_url: &str) -> Answer {
        protocol::handle_game_asset_protocol(&self.inner.cache_dir, request_url)
    }

    /// `dolphinManager.projectPlusLook.keep(card)`. Project+ removed (Settings > Mod Versions): its
    /// card's part of the look is kept first, then the look is made again from the disc and what
    /// was kept, the same as before.
    pub async fn project_plus_look_keep(&self, card: &str) -> IpcResult<()> {
        self.game_assets_manager.idle().await;
        let disc = self.inner.disc_source().await?;
        let started = ppo_common::js::date_now();
        let with_disc = disc.is_some();
        let opts = KeepSdFilesOptions {
            disc: disc.as_ref().map(disc_input),
            sd_raw_path: card.to_string(),
            dest_dir: self.inner.kept_card_folder.clone(),
            tmp_dir: None,
        };
        let kept = js::blocking(move || keep_sd_files(&opts).map_err(thrown)).await?;
        LOG.info(format!(
            "Kept {} files ({} bytes) of {card} for the launcher's look in {} ({} the disc, {} s)",
            kept.files,
            kept.bytes,
            self.inner.kept_card_folder,
            if with_disc { "with" } else { "without" },
            ppo_common::js::to_fixed((ppo_common::js::date_now() - started) / 1000.0, 1),
        ));
        Ok(())
    }

    /// `dolphinManager.projectPlusLook.refresh()`.
    pub async fn project_plus_look_refresh(&self) -> IpcResult<()> {
        self.game_assets_manager.refresh(false).await.map(|_| ())
    }

    /// The listener of `settingsManager.onSettingChange("isoPath", ...)`: a new disc (or none)
    /// changes the look; so does the first run with a disc. Nobody waits for it (a failure is only
    /// logged): start it when the setting has changed.
    pub fn on_iso_path_changed(&self) -> BoxFuture<'static, IpcResult<()>> {
        let this = self.clone();
        // The User folder may need seeding first so the SD card is there.
        let ensured = this.inner.dolphin_manager.ensure_netplay_user_folder();
        async move {
            let _ = ensured.await;
            this.game_assets_manager.refresh(false).await.map(|_| ())
        }
        .boxed()
    }

    /// The listener of `dolphinManager.events.subscribe(...)`. First run: the disc is often chosen
    /// while P+'s files (the SD card, with the background gradient) are still downloading, so the
    /// first extraction is disc-only. Extract again once the Dolphin set-up has put the SD card in
    /// place, instead of on the next start.
    pub fn on_dolphin_event(&self, event: &DolphinEvent) {
        let DolphinEvent::DownloadComplete(complete) = event else {
            return;
        };
        if complete.dolphin_type == DolphinLaunchType::Netplay
            && !self.inner.sd_card_seen.load(Ordering::SeqCst)
            && (self.inner.iso_path)().is_some_and(|path| !path.is_empty())
            && js::exists_sync(&self.inner.netplay_sd_card())
        {
            let refresh = self.game_assets_manager.refresh(false);
            tokio::spawn(async move {
                if let Err(err) = refresh.await {
                    LOG.error(err.js_string());
                }
            });
        }
    }
}

/// `setupGameAssetsIpc({ settingsManager, dolphinManager, checkIso, findGameCard })`. Called inside
/// the launcher's tokio runtime: the first look at the cache starts here, once the app is ready.
pub fn setup(registry: &mut Registry, events: Events, deps: GameAssetsSetup) -> GameAssets {
    let GameAssetsSetup { is_packaged, cwd, user_data, env, when_ready, iso_path, dolphin_manager, check_iso, find_game_card } =
        deps;
    let place = Place { is_packaged, cwd, user_data, env };
    let cache_dir = join(&[&place.cache_root(), "theme"]);
    let kept_card_folder = join(&[&place.cache_root(), "pplus-card"]);
    let inner = Arc::new(Inner {
        place,
        cache_dir: cache_dir.clone(),
        kept_card_folder,
        sd_card_seen: AtomicBool::new(false),
        iso_path,
        dolphin_manager,
        check_iso,
    });

    let manager = GameAssetsManager::new(
        cache_dir.clone(),
        source_resolver({
            let inner = inner.clone();
            move || {
                let inner = inner.clone();
                async move { inner.sources().await }
            }
        }),
        extract_game_assets(),
        Some(fill_missing_game_assets()),
        Some(Arc::new(game_assets_need_fill)),
    );

    // (The listener lives as long as the manager: nothing takes it off.)
    let _ = manager.on_state_change(move |state| {
        events.emit(GAME_ASSETS_STATE_CHANGED_EVENT, StateAnswer { state: state.clone() });
    });

    // (Each endpoint takes the bridge's value, any payload; the IPC hash then rejects
    // for a BigInt in it, after the handler: ppo_common::js_payload::hashed.)
    registry.handle_wire(GET_GAME_ASSETS_STATE, {
        let manager = manager.clone();
        move |payload: Value| {
            let manager = manager.clone();
            async move { js_payload::hashed(&js_payload::of(&payload), StateAnswer { state: manager.get_state() }) }
        }
    });
    let character_icons = {
        let manager = manager.clone();
        GameCharacterIcons::new(
            cache_dir.clone(),
            find_game_card.clone(),
            Arc::new(move || {
                let manager = manager.clone();
                async move { manager.idle().await }.boxed()
            }),
        )
    };
    registry.handle_wire(GET_GAME_CHARACTER_ICONS, move |payload: Value| {
        let character_icons = character_icons.clone();
        async move {
            let game = payload.get("game").and_then(Value::as_str).unwrap_or_default().to_owned();
            let characters = character_icons.get(&game).await.unwrap_or_else(|err| {
                LOG.warn(format!("Could not read {game}'s character icons: {}", err.message));
                Value::Null
            });
            js_payload::hashed(&js_payload::of(&payload), serde_json::json!({ "characters": characters }))
        }
    });
    let stage_icons = GameStageIcons::new(
        cache_dir.clone(),
        find_game_card,
        Some({
            let manager = manager.clone();
            Arc::new(move || {
                let manager = manager.clone();
                async move { manager.idle().await }.boxed()
            })
        }),
    );
    // (The bridge's value: `async ({ game })` throws for no payload and for null, and a payload
    // without `game` reads undefined, which is not null.)
    registry.handle_wire(GET_GAME_STAGE_ICONS, move |payload: Value| {
        let stage_icons = stage_icons.clone();
        async move {
            let answer = stage_icons_answer(&stage_icons, &payload).await?;
            js_payload::hashed(&js_payload::of(&payload), answer)
        }
    });
    async fn stage_icons_answer(stage_icons: &Arc<GameStageIcons>, payload: &Value) -> IpcResult<GameStageIconsAnswer> {
        {
            let game = match JsValue::from_wire(payload) {
                JsValue::Undefined => {
                    return Err(IpcError::named("TypeError", "Cannot destructure property 'game' of 'undefined' as it is undefined."))
                }
                JsValue::Null => return Err(IpcError::named("TypeError", "Cannot destructure property 'game' of 'object null' as it is null.")),
                JsValue::Object(object) => object.get("game").cloned().unwrap_or(JsValue::Undefined),
                _ => JsValue::Undefined,
            };
            // (A `game` that is no text: no card is found for it, but `findCard` is still asked.)
            let JsValue::String(game) = game else {
                if let Err(err) = stage_icons.get_other(&game.to_wire()).await {
                    LOG.warn(format!("Could not read {}'s stage icons: {}", string_of(&game), err.message));
                }
                return Ok(GameStageIconsAnswer { stages: Value::Null });
            };
            match stage_icons.get(&game).await {
                Ok(stages) => Ok(GameStageIconsAnswer { stages }),
                Err(err) => {
                    LOG.warn(format!("Could not read {game}'s stage icons: {}", err.message));
                    Ok(GameStageIconsAnswer { stages: Value::Null })
                }
            }
        }
    }
    registry.handle_wire(EXTRACT_GAME_ASSETS, {
        let manager = manager.clone();
        move |payload: Value| {
            let refresh = manager.refresh(true);
            async move {
                let answer = StateAnswer { state: refresh.await? };
                js_payload::hashed(&js_payload::of(&payload), answer)
            }
        }
    });

    let game_assets = GameAssets { game_assets_manager: manager.clone(), inner: inner.clone() };

    let on_ready = async move {
        when_ready.await;
        LOG.info(format!("Game asset cache: {cache_dir}"));
        if let Err(err) = inner.dolphin_manager.ensure_netplay_user_folder().await {
            LOG.warn(format!("Could not prepare the Dolphin User folder: {}", err.js_string()));
        }
        manager.refresh(false).await.map(|_| ())
    };
    tokio::spawn(async move {
        if let Err(err) = on_ready.await {
            LOG.error(err.js_string());
        }
    });

    game_assets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dolphin_manager_error_reaches_the_page_with_its_class_name() {
        let err = of_dolphin(DolphinError::named("DiskSpaceError", "Not enough space"));
        assert_eq!(err.js_string(), "DiskSpaceError: Not enough space");
        assert_eq!(of_dolphin(DolphinError::new("gone")).js_string(), "Error: gone");
    }
}
