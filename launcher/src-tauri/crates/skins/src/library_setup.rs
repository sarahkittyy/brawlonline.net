//! The Skins page's library endpoints (docs/design/skins-library.md): the player's own skins
//! (library.rs), the Install list (listing.rs), thumbnails (thumbnail_service.rs), and the overlay
//! Play starts Project+ with (`play_overlay`).

use crate::card_overlay::write_card_overlay;
use crate::extra_slots::{overlay_files, SkinData, PPLUS_ROOT};
use crate::fighters::by_kind;
use crate::import::{find_skins, ArchiveFile};
use crate::ipc::*;
use crate::library::{CatalogAdd, ImportResult, Library, LibrarySkin, SkinSource};
use crate::listing::{gamebanana_mod, readable_name, BrawlMart, Gamebanana, ListingFile, ListingSort, SkinListing, MAX_DOWNLOAD};
use crate::pack::{bundle_costume, BundleInput};
use ppo_mod_pack::sources::{fetch_link, parse_mart_mod, parse_source, SourceRef};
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

/// The overlay Play starts Project+ with: the enabled skins in extra slots of `card`, written to
/// `<userData>/skins/play.overlay`. `None` when no skin is enabled (or skins in game are off).
pub fn play_overlay(user_data: &Path, card: &Path) -> Result<Option<PathBuf>, String> {
    if !skins_in_game() {
        return Ok(None);
    }
    let mut library = Library::open(user_data);
    if library.all().iter().all(|s| !s.enabled) {
        return Ok(None);
    }
    let (fighters, placements) = library.assign(card)?;
    if placements.is_empty() {
        return Ok(None);
    }
    let vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let mut skins = Vec::new();
    for p in placements {
        let pac = std::fs::read(library.pac_path(&p.sha256)).map_err(|e| e.to_string())?;
        let [csp, stc, bp] = library.pictures(&p.sha256);
        skins.push(SkinData { placement: p, pac, csp, stc, bp });
    }
    let files = overlay_files(&vol, PPLUS_ROOT, &fighters, &skins)?;
    drop(vol);
    let out = user_data.join("skins").join("play.overlay");
    write_card_overlay(card, &files, &out)?;
    LOG.info(format!("Play: {} skins in extra slots ({} files)", skins.len(), files.len()));
    Ok(Some(out))
}

/// Settings' disc image and DolphinTool, asked when a library is opened.
pub type DiscSource = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

pub struct LibrarySetup {
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    pub launch_thumbs: crate::thumbnail_service::LaunchThumbs,
    /// The render Dolphin is another's (a video being made, the live preview showing).
    pub render_busy: Arc<dyn Fn() -> bool + Send + Sync>,    /// The Brawl disc and DolphinTool (Settings' disc image), for stock costumes the card leaves to
    /// the disc.
    pub disc: DiscSource,
}

/// [`LibrarySetup::disc`], for every library opened by the endpoints.
static DISC: std::sync::OnceLock<DiscSource> = std::sync::OnceLock::new();

fn open_library(user_data: &Path) -> Library {
    let disc = DISC.get().and_then(|d| d()).map(|(disc, tool)| crate::pack::disc_reader(&disc, Some(&tool)));
    Library::open(user_data).with_disc(disc)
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
    /// "gamebanana" (the default) or "brawlMart".
    #[serde(default)]
    source: Option<String>,
}

#[derive(Deserialize)]
struct InstallPayload {
    #[serde(default)]
    source: Option<String>,
    id: String,
    name: String,
    #[serde(default)]
    author: Option<String>,
}

#[derive(Deserialize)]
struct LinkPayload {
    url: String,
}

#[derive(Deserialize)]
struct PackPayload {
    shas: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogAddPayload {
    item: CatalogAdd,
    /// The costume and its pictures as the catalog serves them, base64.
    costume: String,
    #[serde(default)]
    csp: Option<String>,
    #[serde(default)]
    stc: Option<String>,
    #[serde(default)]
    bp: Option<String>,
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

/// The costumes and pictures of one archive (zip, RAR, 7z) or costume file.
fn files_of(name: &str, data: Vec<u8>) -> Result<Vec<ArchiveFile>, String> {
    let read = ppo_mod_pack::archive::read(&data, name, &crate::pack::wanted, ppo_mod_pack::archive::Limits::default())?;
    Ok(read.entries.into_iter().map(|e| ArchiveFile { path: e.path, data: e.data }).collect())
}

fn listing_for(source: Option<&str>) -> Arc<dyn SkinListing> {
    match source {
        Some("brawlMart") => Arc::new(BrawlMart),
        _ => Arc::new(Gamebanana),
    }
}

/// The file of an entry to install: a readable one, the Project+ one first (vBrawl's last).
fn best_file(files: &[ListingFile]) -> Option<&ListingFile> {
    let rank = |f: &ListingFile| {
        let low = f.name.to_lowercase();
        i8::from(low.contains("vbrawl") || low.contains("brawl_") || low.contains("vanilla")) - i8::from(low.contains("p+") || low.contains("pplus") || low.contains("project"))
    };
    files.iter().filter(|f| f.readable).min_by_key(|f| rank(f))
}

/// What a link stands for, fetched: the file's bytes and name, where it came from, the mod's name
/// and author when the source has them.
struct Fetched {
    bytes: Vec<u8>,
    file_name: String,
    source: SkinSource,
    name: String,
    author: Option<String>,
}

async fn fetch_source(src: &SourceRef) -> Result<Fetched, String> {
    match src {
        SourceRef::Gamebanana { mod_id, file_id } if *mod_id > 0 => {
            let (name, author, files) = gamebanana_mod(*mod_id).await?;
            let file = match file_id {
                Some(id) => files.iter().find(|f| f.id == *id),
                None => best_file(&files),
            }
            .ok_or("No file of this mod can be read")?;
            let bytes = Gamebanana.download(file, MAX_DOWNLOAD).await?;
            let source = Gamebanana.source_of(&mod_id.to_string(), file);
            Ok(Fetched { bytes, file_name: file.name.clone(), source, name, author: Some(author) })
        }
        SourceRef::Gamebanana { file_id: Some(file), .. } => {
            let got = fetch_link(&format!("https://gamebanana.com/dl/{file}")).await?;
            let url = format!("https://gamebanana.com/dl/{file}");
            Ok(Fetched { bytes: got.bytes, file_name: got.name, source: SkinSource::Url { url }, name: String::new(), author: None })
        }
        SourceRef::BrawlMart { id, share } => {
            let page = format!("https://brawlm.art/mod/{id}/{share}");
            let html = ppo_mod_pack::sources::get(&page, 4 * 1024 * 1024).await?;
            let (link, title) = parse_mart_mod(&String::from_utf8_lossy(&html.bytes)).ok_or("No download on this page")?;
            let got = fetch_link(&link).await?;
            let source = SkinSource::BrawlMart { id: id.clone(), share: share.clone(), page };
            Ok(Fetched { bytes: got.bytes, file_name: got.name, source, name: title, author: None })
        }
        SourceRef::Url { url } => {
            let got = fetch_link(url).await?;
            let stem = Path::new(&got.name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(Fetched { bytes: got.bytes, file_name: got.name, source: SkinSource::Url { url: url.clone() }, name: stem, author: None })
        }
        _ => Err("This link can't be fetched".into()),
    }
}

/// Adds what was fetched to the library (and credits its author).
async fn add_fetched(l: &Lock, u: &Path, card: String, got: Fetched) -> Result<ImportResult, IpcError> {
    let Fetched { bytes, file_name, source, name, author } = got;
    if !readable_name(&file_name) && ppo_mod_pack::archive::format_of(&bytes) == ppo_mod_pack::archive::Format::File {
        return Err(IpcError::new("No costume of a fighter found."));
    }
    with_library(l, u, move |lib| {
        let found = find_skins(files_of(&file_name, bytes)?);
        let result = lib.add(found, Some(Path::new(&card)), source, &name)?;
        if let Some(a) = author {
            let shas: Vec<String> = result.added.iter().map(|s| s.sha256.clone()).collect();
            lib.set_author(&shas, &a)?;
        }
        Ok(result)
    })
    .await
}

/// A library skin packed as a catalog bundle (its thumbnail rendered when it can be, within a
/// minute): written to `<userData>/skins/bundles/`.
fn pack_skin(lib: &Library, skin: &LibrarySkin, thumb: Option<Vec<u8>>, bundles: &Path) -> Result<Value, String> {
    let fighter = crate::fighters::by_cosmetic(skin.fighter).ok_or("Unknown fighter")?;
    let pac = std::fs::read(lib.pac_path(&skin.sha256)).map_err(|e| e.to_string())?;
    let report = ppo_mod_pack::verify::Report {
        kind: ppo_mod_pack::verify::Kind::Costume,
        path: skin.origin.clone().unwrap_or_default(),
        verdict: skin.checks.verdict.unwrap_or(ppo_mod_pack::verify::Verdict::OfflineOnly),
        findings: skin.checks.findings.iter().map(|c| ppo_mod_pack::verify::Finding::new(c, "", ppo_mod_pack::verify::Verdict::OfflineOnly)).collect(),
        facts: serde_json::Map::new(),
    };
    let [csp, stc, bp] = lib.pictures(&skin.sha256);
    let source = skin.source.source_ref();
    let (manifest, bytes) = bundle_costume(&BundleInput {
        pac: &pac,
        fighter,
        base_slot: skin.base_slot,
        name: &skin.name,
        author: skin.author.as_deref(),
        source: source.as_ref(),
        path: skin.origin.as_deref().unwrap_or_default(),
        csp: csp.as_ref(),
        stc: stc.as_ref(),
        bp: bp.as_ref(),
        thumb: thumb.as_deref(),
        report: &report,
    });
    ppo_common::fs_stat::create_dir_all(bundles).map_err(|e| e.to_string())?;
    let slug: String = skin.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let path = bundles.join(format!("{}-{}-{}.bundle", fighter.folder, slug.trim_matches('-'), &skin.sha256[..8]));
    std::fs::write(&path, &bytes).map_err(|e| format!("Could not save the bundle: {e}"))?;
    Ok(json!({ "sha256": skin.sha256, "name": skin.name, "size": bytes.len(), "path": path.to_string_lossy(), "manifest": manifest }))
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
    tokio::task::spawn_blocking(move || f(&mut open_library(&user_data)))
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
    let _ = DISC.set(deps.disc.clone());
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

    registry.handle(SKINS_LISTING, move |ListingPayload { kind, page, sort, source }| {
        let lst = listing_for(source.as_deref());
        async move {
            let fighter = by_kind(kind).ok_or_else(|| IpcError::new("Unknown fighter"))?;
            let page = lst.list(u32::from(fighter.cosmetic), page, sort).await.map_err(IpcError::new)?;
            Ok(json!({ "page": page }))
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LISTING_INSTALL, move |InstallPayload { source, id, name, author }| {
        let (l, u, card, lst) = (l.clone(), u.clone(), card(), listing_for(source.as_deref()));
        async move {
            let files = lst.files(&id).await.map_err(IpcError::new)?;
            let file = best_file(&files).ok_or_else(|| IpcError::new("This link only opens in a browser."))?;
            let bytes = lst.download(file, MAX_DOWNLOAD).await.map_err(IpcError::new)?;
            let got = Fetched { bytes, file_name: file.name.clone(), source: lst.source_of(&id, file), name, author };
            let result = add_fetched(&l, &u, card, got).await?;
            LOG.info(format!("Installed {} {id}: {} skins ({} refused)", source.as_deref().unwrap_or("gamebanana"), result.added.len(), result.refused.len()));
            Ok(json!({ "result": result }))
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_IMPORT_LINK, move |LinkPayload { url }| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            let src = parse_source(&url).ok_or_else(|| IpcError::new("This link only opens in a browser."))?;
            let got = fetch_source(&src).await.map_err(IpcError::new)?;
            let result = add_fetched(&l, &u, card, got).await?;
            LOG.info(format!("Imported a link: {} skins ({} refused)", result.added.len(), result.refused.len()));
            Ok(json!({ "result": result }))
        }
    });

    let (l, u, t) = (lock.clone(), user_data.clone(), thumbs.clone());
    registry.handle(SKINS_PACK, move |PackPayload { shas }| {
        let (l, u, t) = (l.clone(), u.clone(), t.clone());
        async move {
            // The pictures first: the thumbnail Dolphin renders the ones not cached (~0.6 s each).
            t.request(&shas);
            let started = std::time::Instant::now();
            while shas.iter().any(|s| t.cached(s).is_none()) && started.elapsed() < std::time::Duration::from_secs(60) {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            let thumbs: Vec<Option<Vec<u8>>> = shas.iter().map(|s| t.cached(s)).collect();
            let bundles = u.join("skins").join("bundles");
            with_library(&l, &u, move |lib| {
                let mut out = Vec::new();
                for (sha, thumb) in shas.iter().zip(thumbs) {
                    let skin = lib.get(sha).ok_or("No such skin")?.clone();
                    out.push(pack_skin(lib, &skin, thumb, &bundles)?);
                }
                Ok(json!({ "bundles": out }))
            })
            .await
        }
    });

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY_ADD_CATALOG, move |p: CatalogAddPayload| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string());
            let costume = b64(&p.costume).map_err(IpcError::new)?;
            let pics = [p.csp, p.stc, p.bp].map(|x| x.and_then(|s| b64(&s).ok()));
            with_library(&l, &u, move |lib| {
                lib.add_catalog(&p.item, &costume, pics, Some(Path::new(&card)))?;
                Ok(skins_json(lib))
            })
            .await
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
