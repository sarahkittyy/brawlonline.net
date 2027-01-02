//! The Skins tab's endpoints. What they need of the Dolphin manager is the `SkinsDolphin` trait.

use crate::hd_textures::{hd_pack, install_hd_textures, installed, remove_hd_textures, HdPack, HD_PACKS};
use crate::texture_packs;
use crate::ipc::*;
use crate::preview_service::{PreviewDeps, SkinPreviewService, SUPERSEDED};
use crate::types::{HdTexturesPhase, HdTexturesProgress, HdTexturesState, SkinPreviewRequest};
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
use ppo_dolphin_install::disk_space::ensure_free_space;
use ppo_dolphin_install::fetch::AbortController;
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOG: Scope = Scope::new("skins");

/// What the endpoints call of the Dolphin manager.
pub trait SkinsDolphin: Send + Sync {
    /// The netplay Dolphin's User folder (its card is `Wii/sd.raw`, its textures `Load/Textures`).
    fn netplay_user_folder(&self) -> String;
    /// The render Dolphin of a preview, reading the card through `overlay` when there is one.
    fn launch_skin_preview_dolphin(&self, overlay: Option<CardOverlay>) -> Arc<dyn RenderDolphin>;
    /// The render Dolphin making library skins' thumbnails (thumbnail_service.rs), reading the card
    /// through `overlay`, at the resolution pictures of `lines` need.
    fn launch_skin_thumbs_dolphin(&self, overlay: CardOverlay, lines: u32) -> Arc<dyn RenderDolphin>;
    /// A render of the queue runs.
    fn render_busy(&self) -> bool;
    /// A game is open (Play's).
    fn is_playing(&self) -> bool {
        false
    }
    /// Settings' disc image and the DolphinTool that reads it (Project+ leaves some stock costumes
    /// to the disc).
    fn disc(&self) -> Option<(String, String)> {
        None
    }
    /// GFX.ini's `[Settings] HiresTextures` of the netplay User folder.
    fn custom_textures_on(&self) -> BoxFuture<'static, bool>;
    /// Sets it.
    fn set_custom_textures(&self, on: bool) -> BoxFuture<'static, Result<(), String>>;
}

pub struct SkinsSetup {
    pub dolphin: Arc<dyn SkinsDolphin>,
    /// `<userData>`.
    pub user_data: String,
    /// The other Brawl builds installed.
    pub builds: crate::library_setup::BuildsSource,
    /// The website's address.
    pub website: String,
    /// The accounts API's (own_mods.rs).
    pub api: String,
    /// The games store's: its catalog's (ppo-dolphin-games).
    pub games: String,
    /// The Music tab's: songs brought in go there.
    pub songs: Option<Arc<dyn crate::bring_in::Songs>>,
    /// The Stages tab's, likewise.
    pub stages: Option<Arc<dyn crate::bring_in::Stages>>,
}

#[derive(Deserialize)]
struct KindPayload {
    kind: u32,
}

#[derive(Deserialize)]
struct PreviewPayload {
    req: SkinPreviewRequest,
}

#[derive(Deserialize)]
struct TextureSetPayload {
    folder: String,
    name: String,
    on: bool,
}

#[derive(Deserialize)]
struct TexturePayload {
    folder: String,
    name: String,
}

#[derive(Deserialize)]
struct HdPayload {
    build: String,
}

#[derive(Deserialize)]
struct HdSetPayload {
    build: String,
    on: bool,
}

/// Runs file work off the async threads.
pub(crate) async fn files<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, IpcError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| IpcError::new(e.to_string()))?.map_err(IpcError::new)
}

/// A pack's switch: the pack in or out of what the games read, and Dolphin's custom textures on for one
/// that goes on (the packs that setting kept off stay off).
async fn set_pack(d: &Arc<dyn SkinsDolphin>, folder: String, name: String, on: bool) -> Result<(), IpcError> {
    let user = d.netplay_user_folder();
    let showing = d.custom_textures_on().await;
    files(move || {
        if on && !showing {
            texture_packs::keep_others_off(&user, &folder, &name)?;
        }
        texture_packs::move_pack(&user, &folder, &name, on)
    })
    .await?;
    if on && !showing {
        d.set_custom_textures(true).await.map_err(ipc_error)?;
    }
    Ok(())
}

/// The packs of a profile (ppo-profiles) on, and unless `too` every other one off. Answers why some could not be.
pub async fn choose_packs(d: &Arc<dyn SkinsDolphin>, wanted: Vec<texture_packs::PackId>, too: bool) -> Result<Vec<String>, String> {
    let (user, showing) = (d.netplay_user_folder(), d.custom_textures_on().await);
    let any = !wanted.is_empty();
    let failed = files(move || Ok(texture_packs::choose(&user, &wanted, showing, too))).await.map_err(|e| e.message)?;
    if any && !showing {
        d.set_custom_textures(true).await?;
    }
    Ok(failed)
}

/// A new pack shown; without one (`there`), Dolphin's custom textures alone go on.
pub(crate) async fn show_pack(d: &Arc<dyn SkinsDolphin>, folder: String, name: String, there: bool) -> Result<(), IpcError> {
    if there {
        return set_pack(d, folder, name, true).await;
    }
    if !d.custom_textures_on().await {
        let user = d.netplay_user_folder();
        files(move || texture_packs::keep_others_off(&user, &folder, &name)).await?;
        d.set_custom_textures(true).await.map_err(ipc_error)?;
    }
    Ok(())
}

/// The installs of HD textures, by game: how each goes, and what stops it.
#[derive(Default)]
struct Hd {
    progress: BTreeMap<&'static str, HdTexturesProgress>,
    abort: BTreeMap<&'static str, AbortController>,
}

fn pack_of(build: &str) -> Result<&'static HdPack, IpcError> {
    hd_pack(build).ok_or_else(|| ipc_error("No such texture pack".into()))
}

pub(crate) fn ipc_error(message: String) -> IpcError {
    IpcError::new(message)
}

/// Registers the endpoints; answers the live preview, which shows stages too (ppo-stages), and the library, whose skins
/// profiles turn on (ppo-profiles).
pub fn setup(registry: &mut Registry, events: Events, deps: SkinsSetup) -> (Arc<SkinPreviewService>, crate::library_setup::Shelf) {
    let dolphin = deps.dolphin.clone();
    let (d1, d2, d3) = (dolphin.clone(), dolphin.clone(), dolphin.clone());
    let previews = SkinPreviewService::new(PreviewDeps {
        folder: node_path::join(&[&deps.user_data, "skins"]),
        card: Arc::new(move || node_path::join(&[&d1.netplay_user_folder(), "Wii", "sd.raw"])),
        launch: Arc::new(move |overlay| d2.launch_skin_preview_dolphin(overlay)),
        render_busy: Arc::new(move || d3.render_busy()),
        poll: Duration::from_millis(100),
    });

    // The library (library_setup.rs): its thumbnails wait while the live preview shows.
    let shelf = {
        let (d4, d5, d6, d7, d8, d9, p) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), previews.clone());
        crate::library_setup::setup(
            registry,
            events.clone(),
            crate::library_setup::LibrarySetup {
                user_data: std::path::PathBuf::from(&deps.user_data),
                card: Arc::new(move || node_path::join(&[&d4.netplay_user_folder(), "Wii", "sd.raw"])),
                launch_thumbs: Arc::new(move |overlay, lines| d5.launch_skin_thumbs_dolphin(overlay, lines)),
                render_busy: Arc::new(move || d6.render_busy() || p.is_live()),
                playing: Arc::new(move || d9.is_playing()),
                disc: Arc::new(move || d7.disc()),
                builds: deps.builds.clone(),
                netplay_user: Arc::new(move || d8.netplay_user_folder()),
                website: deps.website.clone(),
                own: Arc::new(crate::own_mods::OwnMods::new(&deps.api)),
            },
        )
    };

    let p = previews.clone();
    registry.handle(SKINS_SLOT_COUNT, move |KindPayload { kind }| {
        let p = p.clone();
        async move {
            let count = p.slot_count(kind).await.unwrap_or_else(|err| {
                LOG.warn(format!("Could not read the costumes of {kind}: {err}"));
                0
            });
            Ok(json!({ "count": count }))
        }
    });

    let p = previews.clone();
    registry.handle(SKINS_PREVIEW, move |PreviewPayload { req }| {
        let p = p.clone();
        async move {
            let what = format!("{req:?}");
            let result = match p.show(req).await {
                Ok(url) => json!({ "ok": true, "url": url }),
                Err(error) if error == SUPERSEDED => json!({ "ok": false, "error": error }),
                Err(error) => {
                    LOG.warn(format!("Preview of {what} failed: {error}"));
                    json!({ "ok": false, "error": error })
                }
            };
            Ok(json!({ "result": result }))
        }
    });

    let p = previews.clone();
    registry.handle(SKINS_STOP_PREVIEW, move |_: Empty| {
        let p = p.clone();
        async move {
            p.stop().await;
            Ok(Success::OK)
        }
    });

    let hd = Arc::new(Mutex::new(Hd::default()));
    let set_progress = {
        let (hd, events) = (hd.clone(), events.clone());
        Arc::new(move |pack: &HdPack, next: HdTexturesProgress| {
            hd.lock().unwrap().progress.insert(pack.build, next.clone());
            events.emit(SKINS_HD_PROGRESS, json!({ "build": pack.build, "progress": next }));
        })
    };

    let (h, d) = (hd.clone(), dolphin.clone());
    registry.handle(SKINS_HD_STATE, move |_: Empty| {
        let (h, d) = (h.clone(), d.clone());
        async move {
            let user = d.netplay_user_folder();
            let showing = d.custom_textures_on().await;
            let progress = h.lock().unwrap().progress.clone();
            let packs = files(move || {
                Ok(HD_PACKS.map(|pack| {
                    let there = installed(&user, pack);
                    HdTexturesState {
                        build: pack.build.into(),
                        game: pack.game.into(),
                        installed: there.is_some(),
                        enabled: showing && there.as_ref().is_some_and(|(_, on)| *on),
                        size: there.map_or(pack.bytes, |(dir, _)| texture_packs::measure(std::path::Path::new(&dir)).1),
                        progress: progress.get(pack.build).cloned().unwrap_or_else(HdTexturesProgress::idle),
                    }
                }))
            })
            .await?;
            Ok(json!({ "packs": packs }))
        }
    });

    let (h, d, sp, games) = (hd.clone(), dolphin.clone(), set_progress.clone(), deps.games.clone());
    registry.handle(SKINS_HD_INSTALL, move |HdPayload { build }| {
        let (h, d, sp, games) = (h.clone(), d.clone(), sp.clone(), games.clone());
        async move {
            let pack = pack_of(&build)?;
            let controller = AbortController::new();
            {
                let mut hd = h.lock().unwrap();
                if hd.abort.contains_key(pack.build) {
                    return Ok(Success::OK);
                }
                hd.abort.insert(pack.build, controller.clone());
            }
            sp(pack, HdTexturesProgress { state: HdTexturesPhase::Installing, current: 0, total: 0, error: None });
            tokio::spawn(async move {
                let user = d.netplay_user_folder();
                let signal = controller.signal();
                let mut last = Instant::now();
                let sp2 = sp.clone();
                let mut on_progress = move |current: u64, total: u64| {
                    if current == total || last.elapsed() > Duration::from_millis(250) {
                        last = Instant::now();
                        sp2(pack, HdTexturesProgress { state: HdTexturesPhase::Installing, current, total, error: None });
                    }
                };
                let mut result = match ensure_free_space(&user, pack.bytes as f64, &format!("The {} HD textures", pack.game), None).await {
                    Ok(()) => install_hd_textures(&user, pack, &games, &signal, &mut on_progress).await,
                    Err(e) => Err(e.message),
                };
                if result.is_ok() {
                    let id = pack.id();
                    result = set_pack(&d, id.folder, id.name, true).await.map_err(|e| e.to_string());
                }
                h.lock().unwrap().abort.remove(pack.build);
                match result {
                    Ok(()) => {
                        LOG.info(format!("Installed the {} HD textures", pack.game));
                        sp(pack, HdTexturesProgress::idle());
                    }
                    Err(err) => {
                        let cancelled = signal.aborted();
                        LOG.warn(format!("{} HD textures: {}", pack.game, if cancelled { "cancelled" } else { err.as_str() }));
                        sp(pack, if cancelled {
                            HdTexturesProgress::idle()
                        } else {
                            HdTexturesProgress { state: HdTexturesPhase::Error, current: 0, total: 0, error: Some(err) }
                        });
                    }
                }
            });
            Ok(Success::OK)
        }
    });

    let h = hd.clone();
    registry.handle(SKINS_HD_CANCEL, move |HdPayload { build }| {
        let h = h.clone();
        async move {
            if let Some(abort) = h.lock().unwrap().abort.get(build.as_str()) {
                abort.abort();
            }
            Ok(Success::OK)
        }
    });

    let (h, d) = (hd.clone(), dolphin.clone());
    registry.handle(SKINS_HD_REMOVE, move |HdPayload { build }| {
        let (h, d) = (h.clone(), d.clone());
        async move {
            let pack = pack_of(&build)?;
            if let Some(abort) = h.lock().unwrap().abort.get(pack.build) {
                abort.abort();
            }
            remove_hd_textures(&d.netplay_user_folder(), pack).await.map_err(ipc_error)?;
            Ok(Success::OK)
        }
    });

    let d = dolphin.clone();
    registry.handle(SKINS_HD_SET, move |HdSetPayload { build, on }| {
        let d = d.clone();
        async move {
            let id = pack_of(&build)?.id();
            set_pack(&d, id.folder, id.name, on).await?;
            Ok(Success::OK)
        }
    });

    let d = dolphin.clone();
    registry.handle(SKINS_TEXTURE_SET, move |TextureSetPayload { folder, name, on }| {
        let d = d.clone();
        async move {
            set_pack(&d, folder, name, on).await?;
            Ok(Success::OK)
        }
    });

    let d = dolphin.clone();
    registry.handle(SKINS_TEXTURES, move |_: Empty| {
        let d = d.clone();
        async move {
            let (user, showing) = (d.netplay_user_folder(), d.custom_textures_on().await);
            let packs = files(move || Ok(texture_packs::list(&user, showing))).await?;
            Ok(json!({ "packs": packs }))
        }
    });

    crate::bring_in::setup(registry, dolphin.clone(), shelf.clone(), deps.builds.clone(), deps.songs.clone(), deps.stages.clone());

    let d = dolphin.clone();
    registry.handle(SKINS_TEXTURE_REMOVE, move |TexturePayload { folder, name }| {
        let user = d.netplay_user_folder();
        async move {
            files(move || texture_packs::remove(&user, &folder, &name)).await?;
            Ok(Success::OK)
        }
    });
    (previews, shelf)
}
