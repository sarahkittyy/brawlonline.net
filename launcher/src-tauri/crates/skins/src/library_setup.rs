//! The Skins page's library endpoints (docs/design/skins-library.md): the player's own skins
//! (library.rs), the Install list (listing.rs), thumbnails (thumbnail_service.rs), and the card list
//! a Dolphin starts with (`card_list`; card_list.rs), with Project+'s overlay (`play_overlay`).

use crate::card_list::{write_list, BuildCard, ListUse};
use crate::checked::Checked;
use crate::card_overlay::write_card_overlay_v2;
use crate::extra_slots::{overlay_files, SkinData, PPLUS_ROOT};
use crate::fighters::{by_cosmetic, by_kind};
use crate::import::{find_skins, ArchiveFile};
use crate::ipc::*;
use crate::library::{ImportRefusal, ImportResult, Library, LibrarySkin, OnCostume, SkinSource, PPLUS};
use crate::looked;
use crate::stock_pictures::StockPictures;
use crate::listing::{gamebanana_mod, mart_files, readable_name, BrawlMart, Gamebanana, ListingFile, ListingSort, SkinListing, MAX_DOWNLOAD};
use crate::online::{online_files, pictures, play_files};
use crate::replace::{default_slot, named_number, BuildCostumes, ReplaceSlot};
use ppo_mod_pack::sources::{fetch_link, parse_source, OnBytes, SourceRef};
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

/// Whether Play's Project+ gets the library's skins. On: the lock-in carries the stock slot an extra
/// slot stands for, so another machine never looks for a costume it doesn't have, and a skin only
/// this player has shows on this machine alone (harness test_skin_online.py: 0 desyncs).
/// `PPO_SKINS_IN_GAME=0` turns it off.
pub fn skins_in_game() -> bool {
    std::env::var("PPO_SKINS_IN_GAME").map_or(true, |v| v != "0")
}

/// Writes the list of `builds`' cards a Dolphin starts with, for `use_` (card_list.rs), and answers its
/// file.
pub fn card_list(user_data: &Path, online_dir: &Path, builds: &[BuildCard], use_: ListUse) -> Result<PathBuf, String> {
    let pplus = |build: &BuildCard, out: &Path| match use_ {
        ListUse::Play { .. } => play_overlay(user_data, &build.card, online_dir, out),
        _ => make_overlay(user_data, &build.card, out).map(|made| made.is_some()),
    };
    write_list(user_data, &open_library(user_data), builds, disc_of_settings().as_ref(), use_, &pplus)
}

/// The overlay Play starts Project+ with, written to `out`: the enabled
/// skins in extra slots of `card` (while [`skins_in_game`]), and under the names the game plugin's tag
/// records open online (online::play_files). `Online/skins.json` in `online_dir` tells the game of
/// those slots. False when no skin is on.
pub fn play_overlay(user_data: &Path, card: &Path, online_dir: &Path, out: &Path) -> Result<bool, String> {
    let made = make_overlay(user_data, card, out);
    // (Also without skins, or when they can't be used: the last start's slots go.)
    let own = made.as_ref().ok().and_then(|m| m.as_ref()).map_or(&[][..], |own| own);
    online_files::write_skins_file(online_dir, own).map_err(|e| format!("Could not write skins.json: {e}"))?;
    Ok(made?.is_some())
}

/// Writes [`play_overlay`]'s file; the slots in it.
fn make_overlay(user_data: &Path, card: &Path, out: &Path) -> Result<Option<Vec<play_files::OwnSlot>>, String> {
    let mut library = open_library(user_data);
    // Skins added before the card or the disc could show their skeleton, or under older rules.
    match library.recheck(Some(card)) {
        Ok(0) => {}
        Ok(n) => LOG.info(format!("Play: {n} skins checked again")),
        Err(e) => LOG.warn(format!("Play: skins not checked again: {e}")),
    }
    if !skins_in_game() || !library.all().iter().any(|s| s.enabled) {
        return Ok(None);
    }
    let (fighters, placements) = library.assign(card)?;
    if placements.is_empty() {
        return Ok(None);
    }
    let vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let mut skins = Vec::new();
    for p in &placements {
        let pac = std::fs::read(library.pac_path(&p.sha256)).map_err(|e| e.to_string())?;
        let [csp, stc, bp] = library.pictures(&p.sha256);
        skins.push(SkinData { placement: p.clone(), pac, csp, stc, bp });
    }
    let files = overlay_files(&vol, PPLUS_ROOT, &fighters, &skins)?;
    LOG.info(format!("Play: {} skins in extra slots ({} files)", skins.len(), files.len()));
    // The same skins under their marker names, for online matches. P+'s own 2 GB card has about 47 MB
    // free; the game's writes go to the overlay, which Play drops: CARD_MARGIN (8 MB), or a quarter of
    // what is free on a fuller card.
    let free = u64::from(vol.free_clusters()) * vol.cluster_size() as u64;
    let extra: u64 = files.iter().map(|f| f.data.len() as u64).sum();
    let room = free.saturating_sub(extra + play_files::CARD_MARGIN.min(free / 4));
    let dir = pictures::pictures_dir(user_data);
    library_pictures(&library, &dir);
    let placed: Vec<_> = placements.into_iter().filter_map(|p| library.get(&p.sha256).cloned().map(|s| (p, s))).collect();
    let play = play_files::plan(PPLUS_ROOT, &placed, &|sha| library.pac_path(sha), &|sha| pictures::host_path(&dir, sha), room);
    write_card_overlay_v2(card, &files, &play.virtual_files, out)?;
    LOG.info(format!("Play: {} of {} skins show online", play.virtual_files.len(), play.own.len()));
    Ok(Some(play.own))
}

/// The pictures files for a match (online::pictures) of the skins turned on that have pictures and
/// none yet, made at Play's start; those of skins no longer in the library go.
fn library_pictures(library: &Library, dir: &Path) {
    for skin in library.all() {
        if !skin.enabled || pictures::has(dir, &skin.sha256) {
            continue;
        }
        let [csp, stc, bp] = library.pictures(&skin.sha256);
        match pictures::pictures_file(csp.as_ref(), stc.as_ref(), bp.as_ref()) {
            Ok(Some(file)) => {
                if let Err(e) = pictures::write(dir, &skin.sha256, &file) {
                    LOG.warn(format!("Could not write a skin's pictures file: {e}"));
                }
            }
            Ok(None) => {}
            Err(e) => LOG.warn(format!("No pictures file for a skin: {e}")),
        }
    }
    pictures::prune(dir, &library.all().iter().map(|s| s.sha256.clone()).collect());
}

/// Settings' disc image and DolphinTool, asked when a library is opened.
pub type DiscSource = Arc<dyn Fn() -> Option<(String, String)> + Send + Sync>;

pub struct LibrarySetup {
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> String + Send + Sync>,
    /// The website's address (checked.rs).
    pub website: String,
    /// The other Brawl builds installed.
    pub builds: BuildsSource,
    pub launch_thumbs: crate::thumbnail_service::LaunchThumbs,
    /// The render Dolphin is another's (a video being made, the live preview showing).
    pub render_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The Brawl disc and DolphinTool (Settings' disc image), for stock costumes the card leaves to
    /// the disc.
    pub disc: DiscSource,
}

/// [`LibrarySetup::disc`], for every library opened by the endpoints.
static DISC: std::sync::OnceLock<DiscSource> = std::sync::OnceLock::new();

/// The other Brawl builds installed, as asked now.
pub type BuildsSource = Arc<dyn Fn() -> Vec<BuildCard> + Send + Sync>;

/// Sets the disc for a tool that uses this module without the endpoints.
pub fn use_disc(disc: DiscSource) {
    let _ = DISC.set(disc);
}

fn disc_of_settings() -> Option<crate::pack::DiscRead> {
    DISC.get().and_then(|d| d()).map(|(disc, tool)| crate::pack::disc_reader(&disc, Some(&tool)))
}

fn open_library(user_data: &Path) -> Library {
    Library::open(user_data).with_disc(disc_of_settings())
}

/// The costumes of `build` that the skin `sha256` may replace, and the number its file is named after.
fn replace_slots(library: &Library, build: &BuildCard, sha256: &str) -> Result<(Vec<ReplaceSlot>, Option<u32>), String> {
    let skin = library.get(sha256).ok_or("No such skin")?;
    let fighter = by_cosmetic(skin.fighter).ok_or("Unknown fighter")?;
    let pac = std::fs::read(library.pac_path(sha256)).map_err(|e| e.to_string())?;
    let vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let costumes = BuildCostumes::read(&vol, &format!("/{}", build.folder), fighter, disc_of_settings().as_ref())?;
    Ok((costumes.slots(&pac), named_number(skin.origin.as_deref(), fighter)))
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
struct ReplaceSlotsPayload {
    sha256: String,
    build: String,
}

#[derive(Deserialize)]
struct ReplacePayload {
    sha256: String,
    build: String,
    on: bool,
    /// The costume's number; absent: the best one for the skin.
    #[serde(default)]
    no: Option<u32>,
}

#[derive(Deserialize)]
struct ListingPayload {
    /// gmCharacterKind; none: every fighter.
    #[serde(default)]
    kind: Option<u32>,
    #[serde(default)]
    search: Option<String>,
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
    /// Only these of its skins.
    #[serde(default)]
    shas: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct LinkPayload {
    url: String,
}

#[derive(Deserialize)]
struct ThumbsPayload {
    shas: Vec<String>,
}

#[derive(Deserialize)]
struct PicturesPayload {
    shas: Vec<String>,
    /// A mod looked at (looked.rs), whose skins they are.
    #[serde(default)]
    looked: Option<String>,
}

fn png_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

/// The costumes and pictures of one archive (zip, RAR, 7z) or costume file.
pub fn files_of(name: &str, data: Vec<u8>) -> Result<Vec<ArchiveFile>, String> {
    let read = ppo_mod_pack::archive::read(&data, name, &crate::pack::wanted, ppo_mod_pack::archive::Limits::default())?;
    Ok(read.entries.into_iter().map(|e| ArchiveFile { path: e.path, data: e.data }).collect())
}

fn listing_for(source: Option<&str>) -> Arc<dyn SkinListing> {
    match source {
        Some("brawlMart") => Arc::new(BrawlMart),
        _ => Arc::new(Gamebanana),
    }
}

/// The file of an entry to install: a readable one, the Project+ one first, then vBrawl's; last the ones
/// with no costume in them by their name (a BrawlCrate CSS project, Dolphin textures).
pub fn best_file(files: &[ListingFile]) -> Option<&ListingFile> {
    let rank = |f: &ListingFile| {
        let low = f.name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
        if has(&["csproject", "cssproject", "css_project", "css-project", "dolphin", "texture"]) {
            return 2;
        }
        i8::from(has(&["vbrawl", "brawl_", "vanilla"])) - i8::from(has(&["p+", "pplus", "project"]))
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
            let bytes = Gamebanana.download(file, MAX_DOWNLOAD, None).await?.bytes;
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
            let (title, files) = mart_files(&page).await?;
            let file = best_file(&files).ok_or("This link only opens in a browser.")?;
            let got = BrawlMart.download(file, MAX_DOWNLOAD, None).await?;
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

/// How much of an entry's progress is its download; the rest is its costumes' checks.
const DOWNLOAD_PART: f64 = 0.7;

/// Tells the page how far an entry is (SKINS_LISTING_PROGRESS), once for each percent.
struct Telling {
    events: Events,
    source: String,
    id: String,
    /// The last one told.
    percent: std::sync::atomic::AtomicU32,
}

impl Telling {
    fn new(events: &Events, p: &InstallPayload) -> Arc<Telling> {
        let source = p.source.as_deref().unwrap_or("gamebanana").to_owned();
        Arc::new(Telling { events: events.clone(), source, id: p.id.clone(), percent: 0.into() })
    }

    fn send(&self, progress: Option<f64>) {
        self.events.emit(SKINS_LISTING_PROGRESS, json!({ "source": self.source, "id": self.id, "progress": progress }));
    }

    /// `part` of the way there (never back: costumes are checked on several threads).
    fn at(&self, part: f64) {
        let percent = (part.clamp(0.0, 1.0) * 100.0) as u32;
        if self.percent.fetch_max(percent, std::sync::atomic::Ordering::Relaxed) < percent {
            self.send(Some(f64::from(percent) / 100.0));
        }
    }

    fn downloaded(&self, here: u64, of: u64) {
        if of > 0 {
            self.at(DOWNLOAD_PART * here as f64 / of as f64);
        }
    }

    fn checked(&self, done: usize, of: usize) {
        self.at(DOWNLOAD_PART + (1.0 - DOWNLOAD_PART) * done as f64 / of.max(1) as f64);
    }
}

/// Taken by whoever looks at an entry: an install pressed while its page is still looking at it waits for that and
/// takes what it found, instead of downloading it a second time.
fn turn_of(entry: &str) -> Arc<tokio::sync::Mutex<()>> {
    type Turns = std::collections::BTreeMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>;
    static TURNS: std::sync::Mutex<Turns> = std::sync::Mutex::new(Turns::new());
    let mut turns = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    turns.retain(|_, t| t.strong_count() > 0);
    if let Some(turn) = turns.get(entry).and_then(std::sync::Weak::upgrade) {
        return turn;
    }
    let turn = Arc::default();
    turns.insert(entry.to_owned(), Arc::downgrade(&turn));
    turn
}

/// The entry `id` of a list, downloaded and checked, or as it was found before (looked.rs): its key
/// there, its library and what an install of all of it answers. The page is told how it goes.
async fn look_at(events: &Events, u: &Path, card: String, p: &InstallPayload) -> Result<(String, Library, ImportResult), IpcError> {
    let turn = turn_of(&format!("{}-{}", p.source.as_deref().unwrap_or("gamebanana"), p.id));
    let _turn = turn.lock().await;
    let tell = Telling::new(events, p);
    let looked = look_at_now(&tell, u, card, p).await;
    match &looked {
        Ok(_) => tell.at(1.0),
        Err(_) => tell.send(None),
    }
    looked
}

async fn look_at_now(tell: &Arc<Telling>, u: &Path, card: String, p: &InstallPayload) -> Result<(String, Library, ImportResult), IpcError> {
    let lst = listing_for(p.source.as_deref());
    let files = lst.files(&p.id).await.map_err(IpcError::new)?;
    let file = best_file(&files).ok_or_else(|| IpcError::new("This link only opens in a browser."))?.clone();
    // (A new version of a mod is another file. Brawl Mart's files have no number: the entry's own.)
    let key = format!("{}-{}-{}", p.source.as_deref().unwrap_or("gamebanana"), p.id, file.id);
    let (u, card) = (u.to_owned(), PathBuf::from(card));
    let before = {
        let _turn = LOOKS.lock().await;
        let (u, key, card) = (u.clone(), key.clone(), card.clone());
        tokio::task::spawn_blocking(move || looked::kept(&u, &key, &card, disc_of_settings())).await.map_err(|e| IpcError::new(e.to_string()))?
    };
    if let Some((lib, result)) = before {
        return Ok((key, lib, result));
    }
    tell.send(Some(0.0));
    let (t, size) = (tell.clone(), file.size);
    // (GameBanana's list has the size; for Brawl Mart's files it is the host's to say.)
    let on_bytes: OnBytes = Arc::new(move |here, of| t.downloaded(here, if of > 0 { of } else { size }));
    let got = lst.download(&file, MAX_DOWNLOAD, Some(on_bytes)).await.map_err(IpcError::new)?;
    // (The host's name of it: a link of Brawl Mart's often has none, and a costume alone is known by its name.)
    let (bytes, file_name) = (got.bytes, if readable_name(&got.name) { got.name } else { file.name.clone() });
    if !readable_name(&file_name) && ppo_mod_pack::archive::format_of(&bytes) == ppo_mod_pack::archive::Format::File {
        return Err(IpcError::new("No costume of a fighter found."));
    }
    let (source, name, author, k) = (lst.source_of(&p.id, &file), p.name.clone(), p.author.clone(), key.clone());
    let t = tell.clone();
    let on_costume: OnCostume = Arc::new(move |done, of| t.checked(done, of));
    let _turn = LOOKS.lock().await;
    let (lib, result) = tokio::task::spawn_blocking(move || {
        let found = find_skins(files_of(&file_name, bytes)?);
        looked::look(&u, &k, found, &card, disc_of_settings(), source, &name, author.as_deref(), Some(on_costume))
    })
    .await
    .map_err(|e| IpcError::new(e.to_string()))?
    .map_err(IpcError::new)?;
    Ok((key, lib, result))
}

/// The pictures of `skins`, of the library `lib`: each its own, else Project+'s of the costume it stands for.
fn pictures_json(lib: &Library, skins: &[LibrarySkin], stock: &StockPictures, card: &Path) -> Value {
    let costumes: Vec<(u32, u32)> = skins.iter().filter(|s| !(s.has_csp && s.has_stc && s.has_bp)).map(|s| (s.kind, s.base_slot)).collect();
    let stock = stock.of(card, &costumes);
    let mut out = serde_json::Map::new();
    for s in skins {
        let base = stock.get(&(s.kind, s.base_slot));
        let mut one = serde_json::Map::new();
        for (i, (kind, has)) in [("csp", s.has_csp), ("stc", s.has_stc), ("bp", s.has_bp)].into_iter().enumerate() {
            let own = has.then(|| lib.picture_path(&s.sha256, kind).and_then(|p| std::fs::read(p).ok())).flatten();
            one.insert(kind.into(), match (own, base.and_then(|b| b[i].as_ref())) {
                (Some(png), _) => json!({ "url": png_url(&png), "own": true }),
                (None, Some(png)) => json!({ "url": png_url(png), "own": false }),
                (None, None) => Value::Null,
            });
        }
        out.insert(s.sha256.clone(), Value::Object(one));
    }
    Value::Object(out)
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

/// Serializes the library's changes (each a read, a change and a save of the manifest).
type Lock = Arc<tokio::sync::Mutex<()>>;

/// Held while a mod is looked at (looked.rs): it has a library of its own, so the player's isn't kept waiting.
static LOOKS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

    let (l, u, card) = (lock.clone(), user_data.clone(), deps.card.clone());
    registry.handle(SKINS_LIBRARY, move |_: ppo_ipc::Empty| {
        let (l, u, card) = (l.clone(), u.clone(), card());
        async move {
            with_library(&l, &u, move |lib| {
                // Once the card (or the disc) is there, skins added before it are checked again.
                if let Err(e) = lib.recheck(Some(Path::new(&card))) {
                    LOG.warn(format!("Skins not checked again: {e}"));
                }
                Ok(skins_json(lib))
            })
            .await
        }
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

    let builds = deps.builds.clone();
    registry.handle(SKINS_BUILDS, move |_: ppo_ipc::Empty| {
        let builds = builds();
        async move { Ok(json!({ "builds": builds.iter().map(|b| json!({ "id": b.id, "name": b.name })).collect::<Vec<_>>() })) }
    });

    let build_of = {
        let builds = deps.builds.clone();
        move |id: &str| builds().into_iter().find(|b| b.id == id && b.id != PPLUS).ok_or_else(|| IpcError::new("This game is not installed."))
    };
    let (l, u, of) = (lock.clone(), user_data.clone(), build_of.clone());
    registry.handle(SKINS_REPLACE_SLOTS, move |ReplaceSlotsPayload { sha256, build }| {
        let (l, u, build) = (l.clone(), u.clone(), of(&build));
        async move {
            let build = build?;
            let slots = with_library(&l, &u, move |lib| replace_slots(lib, &build, &sha256)).await?.0;
            Ok(json!({ "slots": slots }))
        }
    });

    let (l, u, of) = (lock.clone(), user_data.clone(), build_of);
    registry.handle(SKINS_REPLACE, move |ReplacePayload { sha256, build, on, no }| {
        let (l, u, build) = (l.clone(), u.clone(), of(&build));
        async move {
            let build = build?;
            with_library(&l, &u, move |lib| {
                let no = if on {
                    let (slots, named) = replace_slots(lib, &build, &sha256)?;
                    let fighter = lib.get(&sha256).map_or(0, |s| s.fighter);
                    let pick = match no {
                        Some(no) => slots.iter().find(|s| s.no == no).map(|s| s.no),
                        None => default_slot(&slots, named, &lib.replaced(&build.id, fighter, &sha256)),
                    };
                    Some(pick.ok_or("Can't be used with this fighter.")?)
                } else {
                    None
                };
                lib.set_replace(&sha256, &build.id, no)?;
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

    let checked = Arc::new(Checked::new(&deps.website, &user_data));
    registry.handle(SKINS_LISTING, move |ListingPayload { kind, search, page, sort, source }| {
        let (lst, checked) = (listing_for(source.as_deref()), checked.clone());
        async move {
            let fighter = match kind {
                Some(k) => Some(u32::from(by_kind(k).ok_or_else(|| IpcError::new("Unknown fighter"))?.cosmetic)),
                None => None,
            };
            let mut page = lst.list(fighter, search.as_deref().unwrap_or(""), page, sort).await.map_err(IpcError::new)?;
            page.checked = source.as_deref() != Some("brawlMart") && checked.mark(&mut page.items, lst.as_ref()).await;
            Ok(json!({ "page": page }))
        }
    });

    let (u, card, e) = (user_data.clone(), deps.card.clone(), events.clone());
    registry.handle(SKINS_LISTING_LOOK, move |p: InstallPayload| {
        let (u, card, e) = (u.clone(), card(), e.clone());
        async move {
            let (key, lib, result) = look_at(&e, &u, card, &p).await?;
            LOG.info(format!("Looked at {key}: {} skins ({} refused)", result.added.len(), result.refused.len()));
            for r in &result.refused {
                if let ImportRefusal::NotACostume { path, detail } = r {
                    LOG.info(format!("Refused {path}: {detail}"));
                }
            }
            Ok(json!({ "key": key, "folder": lib.files().to_string_lossy(), "result": result }))
        }
    });

    let (l, u, card, e) = (lock.clone(), user_data.clone(), deps.card.clone(), events.clone());
    registry.handle(SKINS_LISTING_INSTALL, move |p: InstallPayload| {
        let (l, u, card, e) = (l.clone(), u.clone(), card(), e.clone());
        async move {
            let (key, from, mut result) = look_at(&e, &u, card, &p).await?;
            result.added = with_library(&l, &u, move |lib| lib.take(&from, p.shas.as_deref())).await?;
            LOG.info(format!("Installed {key}: {} skins ({} refused)", result.added.len(), result.refused.len()));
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

    let t = thumbs.clone();
    registry.handle(SKINS_THUMBS, move |ThumbsPayload { shas }| {
        let t = t.clone();
        async move {
            let made = t.request(&shas);
            let urls: serde_json::Map<String, Value> = made.into_iter().map(|(sha, png)| (sha, json!(png_url(&png)))).collect();
            Ok(json!({ "thumbs": urls }))
        }
    });

    let (u, card, stock) = (user_data.clone(), deps.card.clone(), Arc::new(StockPictures::default()));
    registry.handle(SKINS_LIBRARY_PICTURES, move |PicturesPayload { shas, looked }| {
        let (u, card, stock) = (u.clone(), card(), stock.clone());
        async move {
            let pictures = tokio::task::spawn_blocking(move || {
                let lib = Library::open(&looked.map_or(u.clone(), |key| looked::dir_of(&u, &key)));
                let skins: Vec<LibrarySkin> = shas.iter().filter_map(|s| lib.get(s).cloned()).collect();
                pictures_json(&lib, &skins, &stock, Path::new(&card))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?;
            Ok(json!({ "pictures": pictures }))
        }
    });

    let (l, u, t) = (lock.clone(), user_data.clone(), thumbs.clone());
    registry.handle(SKINS_LIBRARY_CLEAR, move |ThumbsPayload { shas }| {
        let (l, u, t) = (l.clone(), u.clone(), t.clone());
        async move {
            for sha in &shas {
                t.forget(sha);
            }
            with_library(&l, &u, move |lib| {
                lib.remove_all(&shas)?;
                Ok(skins_json(lib))
            })
            .await
        }
    });

    let u = user_data.clone();
    registry.handle(SKINS_DISK, move |_: ppo_ipc::Empty| {
        let u = u.clone();
        async move {
            let (skins, cache) = tokio::task::spawn_blocking(move || {
                let size = |dir: PathBuf| crate::texture_packs::measure(&dir).1;
                let skins = u.join("skins");
                (size(skins.join("library")), size(skins.join("thumbs")) + size(looked::looked_dir(&u)))
            })
            .await
            .map_err(|e| IpcError::new(e.to_string()))?;
            Ok(json!({ "skins": skins, "cache": cache }))
        }
    });

    let (l, u, t) = (lock.clone(), user_data.clone(), thumbs.clone());
    registry.handle(SKINS_CLEAR_CACHE, move |_: ppo_ipc::Empty| {
        let (l, u, t) = (l.clone(), u.clone(), t.clone());
        async move {
            let (_turn, _looks) = (l.lock().await, LOOKS.lock().await);
            t.clear();
            let _ = tokio::fs::remove_dir_all(looked::looked_dir(&u)).await;
            Ok(ppo_ipc::Success::OK)
        }
    });

    thumbs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_goes_from_the_download_to_the_checks_and_never_back() {
        let sent = Arc::new(ppo_ipc::RecordedEvents::default());
        let p: InstallPayload = serde_json::from_value(json!({ "id": "5", "name": "Mario" })).unwrap();
        let tell = Telling::new(&Events::new(sent.clone()), &p);
        tell.downloaded(10, 0); // A host that doesn't say how much there is.
        tell.downloaded(500, 1000);
        tell.downloaded(501, 1000); // (The same percent.)
        tell.downloaded(1000, 1000);
        tell.checked(2, 2);
        tell.checked(1, 2);
        let told: Vec<Value> = sent.take().into_iter().map(|(channel, v)| {
            assert_eq!((channel.as_str(), &v["source"], &v["id"]), (SKINS_LISTING_PROGRESS, &json!("gamebanana"), &json!("5")));
            v["progress"].clone()
        }).collect();
        assert_eq!(told, [json!(0.35), json!(0.7), json!(1.0)]);
    }

    #[test]
    fn an_entry_has_one_turn_at_a_time() {
        let (a, b) = (turn_of("gamebanana-5"), turn_of("gamebanana-5"));
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &turn_of("gamebanana-6")));
        let _held = a.try_lock().unwrap();
        assert!(b.try_lock().is_err());
    }

    #[test]
    fn the_file_with_the_costume_is_installed() {
        let best = |names: &[&str]| {
            let files: Vec<ListingFile> = names
                .iter()
                .map(|n| ListingFile { id: 0, name: n.to_string(), size: 1, url: String::new(), readable: !n.ends_with(".txt"), md5: String::new(), copy: None })
                .collect();
            best_file(&files).map(|f| f.name.clone())
        };
        assert_eq!(best(&["mario_vbrawl.zip", "mario.zip", "mario_projectm.zip"]).as_deref(), Some("mario_projectm.zip"));
        assert_eq!(best(&["shellmet_mario_csproject.zip", "shellmet_mario.zip"]).as_deref(), Some("shellmet_mario.zip"));
        assert_eq!(best(&["icemario_blue_dolphin.zip", "iceflowermariowii.zip"]).as_deref(), Some("iceflowermariowii.zip"));
        assert_eq!(best(&["notes.txt"]), None);
    }
}
