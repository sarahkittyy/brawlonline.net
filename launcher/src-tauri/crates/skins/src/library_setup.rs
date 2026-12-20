//! The Skins page's library endpoints (docs/design/skins-library.md): the player's own skins
//! (library.rs), the Install list (listing.rs), thumbnails (thumbnail_service.rs), and the overlay
//! Play starts Project+ with (`play_overlay`).

use crate::card_overlay::write_card_overlay_v2;
use crate::extra_slots::{overlay_files, SkinData, PPLUS_ROOT};
use crate::fighters::by_kind;
use crate::import::{find_skins, read_zip, ArchiveFile};
use crate::ipc::*;
use crate::library::{ImportResult, Library, SkinSource};
use crate::listing::{Gamebanana, ListingSort, SkinListing, MAX_DOWNLOAD};
use crate::thumbnail_service::{ThumbDeps, ThumbnailService};
use base64::Engine;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, Registry};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LOG: Scope = Scope::new("skins/library");

/// The largest file imported (a pack of many costumes is a few MB).
const MAX_IMPORT: u64 = 64 * 1024 * 1024;

/// Whether Play's Project+ gets the library's skins. Off until the other machine can be told which
/// stock costume an extra slot stands for (skins-sync: the lock-in carries the base slot): an
/// online opponent's game would otherwise look for a costume file it doesn't have. Turned on for
/// trying it with `PPO_SKINS_IN_GAME=1`.
pub fn skins_in_game() -> bool {
    std::env::var("PPO_SKINS_IN_GAME").is_ok_and(|v| v == "1")
}

/// The overlay Play starts Project+ with: the enabled skins in extra slots of `card` (while
/// [`skins_in_game`]), and every catalog skin this launcher knows plus the player's own extra-slot
/// skins under the names the game plugin's tag records open (sync::play_files, skins online),
/// written to `<userData>/skins/play.overlay`; the record of them for `Online/skins.json` in
/// `<userData>/skins/play-skins.json`. `None` when there is nothing to add. `catalog_skins` false
/// (Settings > Skins off): no catalog skin goes on the card.
pub fn play_overlay(user_data: &Path, card: &Path, catalog_skins: bool) -> Result<Option<PathBuf>, String> {
    let mut library = Library::open(user_data);
    let mut files = Vec::new();
    let mut placed = Vec::new();
    if skins_in_game() && library.all().iter().any(|s| s.enabled) {
        let (fighters, placements) = library.assign(card)?;
        if !placements.is_empty() {
            let vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
            let mut skins = Vec::new();
            for p in &placements {
                let pac = std::fs::read(library.pac_path(&p.sha256)).map_err(|e| e.to_string())?;
                let [csp, stc, bp] = library.pictures(&p.sha256);
                skins.push(SkinData { placement: p.clone(), pac, csp, stc, bp });
            }
            files = overlay_files(&vol, PPLUS_ROOT, &fighters, &skins)?;
            LOG.info(format!("Play: {} skins in extra slots ({} files)", skins.len(), files.len()));
        }
        placed = placements.into_iter().filter_map(|p| library.get(&p.sha256).cloned().map(|s| (p, s))).collect();
    }
    // Skins online: the catalog's and the player's own under their marker names.
    let room = {
        let vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
        let free = u64::from(vol.free_clusters()) * vol.cluster_size() as u64;
        let extra: u64 = files.iter().map(|f| f.data.len() as u64).sum();
        free.saturating_sub(extra + crate::sync::play_files::CARD_MARGIN)
    };
    let catalog = if catalog_skins { crate::sync::catalog::CatalogIndex::load(user_data).items(crate::sync::PPLUS) } else { Vec::new() };
    let cache = crate::sync::cache_dir(user_data);
    let play = crate::sync::play_files::plan(
        PPLUS_ROOT,
        &placed,
        &catalog,
        &|sha| library.pac_path(sha),
        &|sha| cache.join(format!("{sha}.pac")),
        room,
    );
    play.record.save(user_data).map_err(|e| e.to_string())?;
    if files.is_empty() && play.virtual_files.is_empty() {
        return Ok(None);
    }
    let out = user_data.join("skins").join("play.overlay");
    write_card_overlay_v2(card, &files, &play.virtual_files, &out)?;
    LOG.info(format!(
        "Play: {} skin files online ({} catalog skins, {} own slots)",
        play.virtual_files.len(),
        play.record.catalog.len(),
        play.record.own.len()
    ));
    Ok(Some(out))
}

pub struct LibrarySetup {
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    pub launch_thumbs: crate::thumbnail_service::LaunchThumbs,
    /// The render Dolphin is another's (a video being made, the live preview showing).
    pub render_busy: Arc<dyn Fn() -> bool + Send + Sync>,
}

#[derive(Deserialize)]
struct ImportPayload {
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct EnablePayload {
    sha256: String,
    on: bool,
}

#[derive(Deserialize)]
struct ShaPayload {
    sha256: String,
}

#[derive(Deserialize)]
struct ListingPayload {
    kind: u32,
    page: u32,
    #[serde(default)]
    sort: ListingSort,
}

#[derive(Deserialize)]
struct InstallPayload {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
struct ThumbsPayload {
    shas: Vec<String>,
}

#[derive(Deserialize)]
struct PicturePayload {
    sha256: String,
    kind: String,
}

fn png_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// What one archive or costume file holds.
fn files_of(name: &str, data: Vec<u8>) -> Result<Vec<ArchiveFile>, String> {
    if data.starts_with(b"PK\x03\x04") {
        read_zip(&data)
    } else if data.starts_with(b"Rar!") || data.starts_with(b"7z\xBC\xAF") {
        Err("Only .zip archives can be read.".into())
    } else {
        Ok(vec![ArchiveFile { path: name.to_owned(), data }])
    }
}

/// Serializes the library's changes (each a read, a change and a save of the manifest).
type Lock = Arc<tokio::sync::Mutex<()>>;

async fn with_library<T: Send + 'static>(
    lock: &Lock,
    user_data: &Path,
    f: impl FnOnce(&mut Library) -> Result<T, String> + Send + 'static,
) -> Result<T, IpcError> {
    let _turn = lock.lock().await;
    let user_data = user_data.to_path_buf();
    tokio::task::spawn_blocking(move || f(&mut Library::open(&user_data)))
        .await
        .map_err(|e| IpcError::new(e.to_string()))?
        .map_err(IpcError::new)
}

/// The skins, and the folder their files are in (`<sha256>.pac`: the live preview tries one).
fn skins_json(library: &Library) -> Value {
    json!({ "skins": library.all(), "folder": library.files().to_string_lossy() })
}

/// Registers the endpoints; answers the thumbnail service (the live preview stops it).
pub fn setup(registry: &mut Registry, events: Events, deps: LibrarySetup) -> Arc<ThumbnailService> {
    let lock: Lock = Arc::new(tokio::sync::Mutex::new(()));
    let user_data = deps.user_data.clone();
    let events_t = events.clone();
    let thumbs = ThumbnailService::new(ThumbDeps {
        user_data: user_data.clone(),
        card: deps.card.clone(),
        launch: deps.launch_thumbs.clone(),
        busy: deps.render_busy.clone(),
        on_ready: Arc::new(move |sha, png| {
            events_t.emit(SKINS_THUMB_READY, json!({ "sha256": sha, "url": png.as_deref().map(png_url) }));
        }),
    });
    let listing: Arc<dyn SkinListing> = Arc::new(Gamebanana);

    let (l, u) = (lock.clone(), user_data.clone());
    registry.handle(SKINS_LIBRARY, move |_: ppo_ipc::Empty| {
        let (l, u) = (l.clone(), u.clone());
        async move { with_library(&l, &u, |lib| Ok(skins_json(lib))).await }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_IMPORT, move |ImportPayload { paths }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            let mut result = ImportResult::default();
            for path in paths {
                let size = ppo_common::fs_stat::metadata_async(&path).await.map_err(|e| IpcError::new(e.to_string()))?.len();
                if size > MAX_IMPORT {
                    return Err(IpcError::new("The file is too large."));
                }
                let data = tokio::fs::read(&path).await.map_err(|e| IpcError::new(e.to_string()))?;
                let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let stem = Path::new(&name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let card = card.clone();
                let one = with_library(&l, &u, move |lib| {
                    let found = find_skins(files_of(&name, data)?);
                    lib.add(found, Some(Path::new(&card)), SkinSource::File, &stem)
                })
                .await?;
                result.added.extend(one.added);
                result.refused.extend(one.refused);
            }
            LOG.info(format!("Imported {} skins ({} refused)", result.added.len(), result.refused.len()));
            Ok(json!({ "result": result }))
        }
    });

    let (l, u) = (lock.clone(), user_data.clone());
    registry.handle(SKINS_LIBRARY_ENABLE, move |EnablePayload { sha256, on }| {
        let (l, u) = (l.clone(), u.clone());
        async move {
            with_library(&l, &u, move |lib| {
                lib.set_enabled(&sha256, on)?;
                Ok(skins_json(lib))
            })
            .await
        }
    });

    let (l, u, t) = (lock.clone(), user_data.clone(), thumbs.clone());
    registry.handle(SKINS_LIBRARY_REMOVE, move |ShaPayload { sha256 }| {
        let (l, u, t) = (l.clone(), u.clone(), t.clone());
        async move {
            t.forget(&sha256);
            with_library(&l, &u, move |lib| {
                lib.remove(&sha256)?;
                Ok(skins_json(lib))
            })
            .await
        }
    });

    let lst = listing.clone();
    registry.handle(SKINS_LISTING, move |ListingPayload { kind, page, sort }| {
        let lst = lst.clone();
        async move {
            let fighter = by_kind(kind).ok_or_else(|| IpcError::new("Unknown fighter"))?;
            let page = lst.list(u32::from(fighter.cosmetic), page, sort).await.map_err(IpcError::new)?;
            Ok(json!({ "page": page }))
        }
    });

    let (l, u, card, lst) = (lock.clone(), user_data.clone(), deps.card.clone(), listing.clone());
    registry.handle(SKINS_LISTING_INSTALL, move |InstallPayload { id, name }| {
        let (l, u, card, lst) = (l.clone(), u.clone(), card(), lst.clone());
        async move {
            let files = lst.files(id).await.map_err(IpcError::new)?;
            let file = files.iter().find(|f| f.readable).ok_or_else(|| IpcError::new("Only .zip archives can be read."))?;
            let data = lst.download(file, MAX_DOWNLOAD).await.map_err(IpcError::new)?;
            let source = SkinSource::Gamebanana { mod_id: id, file_id: file.id, page: lst.page(id) };
            let file_name = file.name.clone();
            let result = with_library(&l, &u, move |lib| {
                let found = find_skins(files_of(&file_name, data)?);
                lib.add(found, Some(Path::new(&card)), source, &name)
            })
            .await?;
            LOG.info(format!("Installed GameBanana {id}: {} skins ({} refused)", result.added.len(), result.refused.len()));
            Ok(json!({ "result": result }))
        }
    });

    let t = thumbs.clone();
    registry.handle(SKINS_THUMBS, move |ThumbsPayload { shas }| {
        let t = t.clone();
        async move {
            let made = t.request(&shas);
            let urls: serde_json::Map<String, Value> = made.into_iter().map(|(sha, png)| (sha, json!(png_url(&png)))).collect();
            Ok(json!({ "thumbs": urls }))
        }
    });

    let u = user_data.clone();
    registry.handle(SKINS_LIBRARY_PICTURE, move |PicturePayload { sha256, kind }| {
        let u = u.clone();
        async move {
            let path = Library::open(&u).picture_path(&sha256, &kind);
            let url = match path {
                Some(p) => tokio::fs::read(p).await.ok().map(|png| png_url(&png)),
                None => None,
            };
            Ok(json!({ "url": url }))
        }
    });

    thumbs
}
