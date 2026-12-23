//! The Skins tab's endpoints. What they need of the Dolphin manager is the `SkinsDolphin` trait.

use crate::hd_textures::{install_hd_textures, installed, remove_hd_textures, PPLUS_HD_PACK};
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
    /// through `overlay`.
    fn launch_skin_thumbs_dolphin(&self, overlay: CardOverlay) -> Arc<dyn RenderDolphin>;
    /// A render of the queue runs.
    fn render_busy(&self) -> bool;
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
struct TextureImportPayload {
    path: String,
    build: String,
}

#[derive(Deserialize)]
struct TexturePayload {
    folder: String,
    name: String,
}

/// What the HD textures take unpacked, before they are there to measure.
const HD_PACK_BYTES: u64 = 602_603_376;

/// Runs file work off the async threads.
async fn files<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, IpcError> {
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

/// A new pack shown; without one (`there`), Dolphin's custom textures alone go on.
async fn show_pack(d: &Arc<dyn SkinsDolphin>, folder: String, name: String, there: bool) -> Result<(), IpcError> {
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

struct Hd {
    progress: HdTexturesProgress,
    abort: Option<AbortController>,
}

fn ipc_error(message: String) -> IpcError {
    IpcError::new(message)
}

/// Registers the endpoints.
pub fn setup(registry: &mut Registry, events: Events, deps: SkinsSetup) {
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
        let (d4, d5, d6, d7, d8, p) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), previews.clone());
        crate::library_setup::setup(
            registry,
            events.clone(),
            crate::library_setup::LibrarySetup {
                user_data: std::path::PathBuf::from(&deps.user_data),
                card: Arc::new(move || node_path::join(&[&d4.netplay_user_folder(), "Wii", "sd.raw"])),
                launch_thumbs: Arc::new(move |overlay| d5.launch_skin_thumbs_dolphin(overlay)),
                render_busy: Arc::new(move || d6.render_busy() || p.is_live()),
                disc: Arc::new(move || d7.disc()),
                builds: deps.builds.clone(),
                netplay_user: Arc::new(move || d8.netplay_user_folder()),
                website: deps.website.clone(),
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

    let hd = Arc::new(Mutex::new(Hd { progress: HdTexturesProgress::idle(), abort: None }));
    let set_progress = {
        let (hd, events) = (hd.clone(), events.clone());
        Arc::new(move |next: HdTexturesProgress| {
            hd.lock().unwrap().progress = next.clone();
            events.emit(SKINS_HD_PROGRESS, json!({ "progress": next }));
        })
    };

    let (h, d) = (hd.clone(), dolphin.clone());
    registry.handle(SKINS_HD_STATE, move |_: Empty| {
        let (h, d) = (h.clone(), d.clone());
        async move {
            let user = d.netplay_user_folder();
            let showing = d.custom_textures_on().await;
            let state = files(move || {
                Ok(match installed(&user) {
                    Some((dir, on)) => HdTexturesState { installed: true, enabled: on && showing, size: texture_packs::measure(std::path::Path::new(&dir)).1 },
                    None => HdTexturesState { installed: false, enabled: false, size: HD_PACK_BYTES },
                })
            })
            .await?;
            let progress = h.lock().unwrap().progress.clone();
            Ok(json!({ "state": state, "progress": progress }))
        }
    });

    let (h, d, sp) = (hd.clone(), dolphin.clone(), set_progress.clone());
    registry.handle(SKINS_HD_INSTALL, move |_: Empty| {
        let (h, d, sp) = (h.clone(), d.clone(), sp.clone());
        async move {
            let controller = {
                let mut hd = h.lock().unwrap();
                if hd.abort.is_some() {
                    return Ok(Success::OK);
                }
                let controller = AbortController::new();
                hd.abort = Some(controller.clone());
                controller
            };
            sp(HdTexturesProgress { state: HdTexturesPhase::Installing, current: 0, total: 0, error: None });
            tokio::spawn(async move {
                let user = d.netplay_user_folder();
                let signal = controller.signal();
                let mut last = Instant::now();
                let sp2 = sp.clone();
                let mut on_progress = move |current: u64, total: u64| {
                    if current == total || last.elapsed() > Duration::from_millis(250) {
                        last = Instant::now();
                        sp2(HdTexturesProgress { state: HdTexturesPhase::Installing, current, total, error: None });
                    }
                };
                let mut result = match ensure_free_space(&user, HD_PACK_BYTES as f64, "The Project+ HD textures", None).await {
                    Ok(()) => install_hd_textures(&user, &signal, &mut on_progress).await,
                    Err(e) => Err(e.message),
                };
                if result.is_ok() {
                    let folder = crate::card_list::texture_folder(crate::library::PPLUS);
                    result = set_pack(&d, folder, PPLUS_HD_PACK.folder.to_owned(), true).await.map_err(|e| e.to_string());
                }
                match result {
                    Ok(()) => {
                        LOG.info("Installed the Project+ HD textures");
                        sp(HdTexturesProgress::idle());
                    }
                    Err(err) => {
                        let cancelled = signal.aborted();
                        LOG.warn(format!("HD textures: {}", if cancelled { "cancelled" } else { err.as_str() }));
                        sp(if cancelled {
                            HdTexturesProgress::idle()
                        } else {
                            HdTexturesProgress { state: HdTexturesPhase::Error, current: 0, total: 0, error: Some(err) }
                        });
                    }
                }
                h.lock().unwrap().abort = None;
            });
            Ok(Success::OK)
        }
    });

    let h = hd.clone();
    registry.handle(SKINS_HD_CANCEL, move |_: Empty| {
        let h = h.clone();
        async move {
            if let Some(abort) = &h.lock().unwrap().abort {
                abort.abort();
            }
            Ok(Success::OK)
        }
    });

    let (h, d) = (hd.clone(), dolphin.clone());
    registry.handle(SKINS_HD_REMOVE, move |_: Empty| {
        let (h, d) = (h.clone(), d.clone());
        async move {
            if let Some(abort) = &h.lock().unwrap().abort {
                abort.abort();
            }
            remove_hd_textures(&d.netplay_user_folder()).await.map_err(ipc_error)?;
            Ok(Success::OK)
        }
    });

    let d = dolphin.clone();
    registry.handle(SKINS_TEXTURE_SET, move |TextureSetPayload { folder, name, on }| {
        let d = d.clone();
        async move {
            let (folder, name) = if folder.is_empty() {
                (crate::card_list::texture_folder(crate::library::PPLUS), PPLUS_HD_PACK.folder.to_owned())
            } else {
                (folder, name)
            };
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

    let d = dolphin.clone();
    let builds = deps.builds.clone();
    registry.handle(SKINS_TEXTURE_IMPORT, move |TextureImportPayload { path, build }| {
        let (d, builds, shelf) = (d.clone(), builds.clone(), shelf.clone());
        async move {
            if build != crate::library::PPLUS && !builds().iter().any(|b| b.id == build) {
                return Err(ipc_error("This game is not installed.".into()));
            }
            let user = d.netplay_user_folder();
            let folder = crate::card_list::texture_folder(&build);
            let handle = tokio::runtime::Handle::current();
            let u = user.clone();
            // The extra slots skins go in are Project+'s: another game's pack stays one.
            let pplus = build == crate::library::PPLUS;
            let name = files(move || {
                let room = |bytes: u64| handle.block_on(ensure_free_space(&u, bytes as f64, "The textures", None)).map_err(|e| e.message);
                texture_packs::import(&u, &build, std::path::Path::new(&path), &room)
            })
            .await?;
            LOG.info(format!("Texture pack added: {folder}/{name}"));
            let mut result = crate::library::ImportResult::default();
            let mut left = true;
            if pplus {
                let dir = std::path::Path::new(&user).join("Load").join("Textures").join(&folder).join(&name);
                match shelf.take_textures(dir, name.clone(), user).await {
                    Ok(added) => {
                        for why in &added.kept {
                            LOG.info(format!("{name} stays a texture pack: {why}"));
                        }
                        LOG.info(format!("{name}: {} skins{}", added.result.added.len(), if added.left { ", and textures" } else { "" }));
                        (result, left) = (added.result, added.left);
                    }
                    Err(e) => LOG.warn(format!("No skins made of {name}: {e}")),
                }
            }
            // (The pack, or the skins' own sharp pictures.)
            show_pack(&d, folder, name, left).await?;
            Ok(json!({ "result": result }))
        }
    });

    let d = dolphin.clone();
    registry.handle(SKINS_TEXTURE_REMOVE, move |TexturePayload { folder, name }| {
        let user = d.netplay_user_folder();
        async move {
            files(move || texture_packs::remove(&user, &folder, &name)).await?;
            Ok(Success::OK)
        }
    });
}
