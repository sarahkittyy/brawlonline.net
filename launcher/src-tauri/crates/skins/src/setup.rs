//! The Skins tab's endpoints. What they need of the Dolphin manager is the `SkinsDolphin` trait.

use crate::hd_textures::{install_hd_textures, installed, remove_hd_textures};
use crate::ipc::*;
use crate::preview_service::{PreviewDeps, SkinPreviewService, SUPERSEDED};
use crate::types::{HdTexturesPhase, HdTexturesProgress, HdTexturesState, SkinPreviewRequest};
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_dolphin_base::netplay_args::CardOverlay;
use ppo_dolphin_base::render_queue::RenderDolphin;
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
    /// The Brawl Online skin catalog (catalog.rs; `NoCatalog` until the accounts calls are wired).
    pub catalog: Arc<dyn crate::catalog::CatalogClient>,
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
struct OnPayload {
    on: bool,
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
    {
        let (d4, d5, d6, d7, p) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), previews.clone());
        crate::library_setup::setup(
            registry,
            events.clone(),
            crate::library_setup::LibrarySetup {
                user_data: std::path::PathBuf::from(&deps.user_data),
                card: Arc::new(move || node_path::join(&[&d4.netplay_user_folder(), "Wii", "sd.raw"])),
                launch_thumbs: Arc::new(move |overlay| d5.launch_skin_thumbs_dolphin(overlay)),
                render_busy: Arc::new(move || d6.render_busy() || p.is_live()),
                disc: Arc::new(move || d7.disc()),
                catalog: deps.catalog.clone(),
            },
        );
    }

    // Settings > Skins (sync::service, started by the app).
    registry.handle(SKINS_CACHE_STATE, move |_: Empty| async move {
        let (used, cap) = crate::sync::service::instance().map(|s| s.cache_state()).unwrap_or((0, 0));
        Ok(json!({ "used": used, "cap": cap }))
    });
    registry.handle(SKINS_CACHE_CLEAR, move |_: Empty| async move {
        let Some(s) = crate::sync::service::instance() else {
            return Ok(json!({ "cleared": false, "used": 0, "cap": 0 }));
        };
        let cleared = s.clear_cache();
        let (used, cap) = s.cache_state();
        Ok(json!({ "cleared": cleared, "used": used, "cap": cap }))
    });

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
            let state = HdTexturesState { installed: installed(&user), enabled: d.custom_textures_on().await };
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
                let mut result = install_hd_textures(&user, &signal, &mut on_progress).await;
                if result.is_ok() {
                    result = d.set_custom_textures(true).await;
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
    registry.handle(SKINS_SET_CUSTOM_TEXTURES, move |OnPayload { on }| {
        let d = d.clone();
        async move {
            d.set_custom_textures(on).await.map_err(ipc_error)?;
            Ok(Success::OK)
        }
    });
}
