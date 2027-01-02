//! The Stages tab's endpoints, and the files a game's start puts on its card ([`Stages::card_files`]).

use crate::art::{Art, ArtFrom};
use crate::check::{self, instead, stages_in};
use crate::fit::Finding;
use crate::layouts::{self, Layout, Stock};
use crate::library::{stages_dir, Added, For, From, Library, StageSkin};
use crate::platforms::dressed;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, Registry, Success};
use ppo_mod_pack::sources::OnBytes;
use ppo_skins::card_list::BuildCard;
use ppo_skins::card_overlay::{CardFile, VirtualFile};
use ppo_skins::checked::Checked;
use ppo_skins::extra_slots::Image;
use ppo_skins::import::ArchiveFile;
use ppo_skins::installs::{turn_of, Installs, Looking, Telling};
use ppo_skins::library::{SkinSource, PPLUS};
use ppo_skins::library_setup::best_file;
use ppo_skins::listing::{gamebanana_item, Gamebanana, ListingQuery, ListingSort, SkinListing, GAMEBANANA, STAGES};
use ppo_skins::preview_service::{OnStage, SkinPreviewService, SUPERSEDED};
use ppo_skins::types::SkinPreviewRequest;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub mod choices;

const LOG: Scope = Scope::new("stages");
/// Project+'s files on its card.
pub const ROOT: &str = layouts::PPLUS_ROOT;
/// The mods looked at that are kept, all of them together.
const MAX_LOOKED: u64 = 256 << 20;
/// The files looked at in a folder that is imported.
const MAX_FOLDER: usize = 20_000;
/// How many stages are drawn at the same time.
const DRAWERS: usize = 4;

pub struct StagesSetup {
    pub user_data: PathBuf,
    /// The launcher's asset cache (game-asset://cache/): the page's pictures are put in it.
    pub assets: PathBuf,
    /// The Brawl builds installed, Project+ first.
    pub builds: Arc<dyn Fn() -> Vec<BuildCard> + Send + Sync>,
    /// The website's address (the list of checked mods).
    pub website: String,
}

type Stamp = (PathBuf, u64, Option<SystemTime>);
/// A build's own stages as they were read, until its card changes.
type Kept = Arc<Mutex<Option<(Stamp, Arc<Stock>)>>>;

pub struct Stages {
    deps: StagesSetup,
    /// By the build. A lock each: the first read of a card takes seconds, which the other builds don't wait for.
    stock: Mutex<HashMap<String, Kept>>,
    /// The library is read, changed and saved one at a time.
    turn: Mutex<()>,
}

/// A mod looked at: where its stages are, and what was found.
struct Looked {
    key: String,
    lib: Library,
    added: Added,
}

impl Stages {
    pub fn new(deps: StagesSetup) -> Arc<Stages> {
        Arc::new(Stages { deps, stock: Mutex::default(), turn: Mutex::default() })
    }

    fn build(&self, id: &str) -> Result<BuildCard, String> {
        (self.deps.builds)().into_iter().find(|b| b.id == id).ok_or_else(|| "This game is not installed.".into())
    }

    fn stock(&self, build: &str) -> Result<Arc<Stock>, String> {
        let BuildCard { card, name, folder, .. } = self.build(build)?;
        let meta = ppo_common::fs_stat::metadata(&card).map_err(|_| format!("{name}'s SD card is not set up yet. Play once, then try again."))?;
        let stamp = (card.clone(), meta.len(), meta.modified().ok());
        let kept = self.stock.lock().unwrap_or_else(|e| e.into_inner()).entry(build.to_owned()).or_default().clone();
        let mut last = kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, known)) = last.as_ref().filter(|(s, _)| *s == stamp) {
            return Ok(known.clone());
        }
        let start = std::time::Instant::now();
        let read = Arc::new(Stock::read(&card, &layouts::root_of(&card, &folder)?)?);
        LOG.info(format!("{name}: {} layouts read in {:?}", read.layouts.len(), start.elapsed()));
        *last = Some((stamp, read.clone()));
        Ok(read)
    }

    fn library(&self, build: &str) -> Library {
        Library::open(&stages_dir(&self.deps.user_data), build)
    }

    /// Changes the library, and answers what the page shows of it.
    fn change(&self, build: &str, f: impl FnOnce(&mut Library, &Stock) -> Result<(), String>) -> Result<Value, String> {
        let stock = self.stock(build)?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library(build);
        lib.recheck(&stock)?;
        f(&mut lib, &stock)?;
        Ok(json!({ "build": build, "layouts": stock.layouts, "skins": lib.all(), "on": lib.on() }))
    }

    /// New ones show at once, each on the first stage it fits that shows none of the player's yet. Of a mod with a file
    /// for each time of day, the first has the whole stage and the others their time.
    fn turn_on(lib: &mut Library, stock: &Stock, new: &[StageSkin]) -> Result<(), String> {
        for s in new {
            let free = |l: &&Layout| s.checks.on(&l.id) && !lib.on().contains_key(&l.id);
            let with = |l: &&Layout| stock.layouts.iter().any(|w| w.stage == l.stage && w.keys.iter().any(String::is_empty) && lib.on().get(&w.id).is_some_and(|sha| new.iter().any(|n| n.sha256 == *sha)));
            if let Some(time) = check::time_of_day(stock, &s.file).filter(free).filter(with) {
                lib.turn(&s.sha256, &time.id, true)?;
                continue;
            }
            if let Some(layout) = lib.layout_for(s, stock).filter(|l| !lib.on().contains_key(l)) {
                lib.turn(&s.sha256, &layout, true)?;
            }
        }
        Ok(())
    }

    fn add(&self, build: &str, files: Vec<ArchiveFile>, from: &From) -> Result<Vec<StageSkin>, String> {
        let stock = self.stock(build)?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library(build);
        let had: Vec<String> = lib.all().iter().map(|s| s.sha256.clone()).collect();
        let Added { added, refused } = lib.add(&stock, files, from, &|_, _| {})?;
        if added.is_empty() && !refused.is_empty() {
            let large = refused.iter().all(|s| s.checks.findings.contains(&Finding::TooLarge));
            return Err(if large { "This stage is too large for the game." } else { "This stage doesn't fit any stage of the game." }.into());
        }
        let new: Vec<StageSkin> = added.iter().filter(|s| !had.contains(&s.sha256)).cloned().collect();
        Stages::turn_on(&mut lib, &stock, &new)?;
        Ok(added)
    }

    /// The files of the skins that are on in `build`, for a game's start.
    pub fn card_files(&self, build: &BuildCard, for_: For) -> Result<Vec<VirtualFile>, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let lib = self.library(&build.id);
        if lib.on().is_empty() {
            return Ok(Vec::new());
        }
        lib.card_files(&build.card, &layouts::root_of(&build.card, &build.folder)?, for_)
    }

    /// The textures of `build`'s stage select with the pictures of the player's stages.
    pub fn stage_select(&self, build: &BuildCard, for_: For) -> Result<Vec<(String, Image)>, String> {
        let lib = {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            self.library(&build.id)
        };
        if lib.on().is_empty() && lib.chosen_layouts().next().is_none() {
            return Ok(Vec::new());
        }
        // (Those chosen that aren't drawn yet. The page draws the others.)
        lib.on().values().filter(|sha| lib.shows_drawn(sha)).collect::<BTreeSet<_>>().into_iter().for_each(|sha| self.draw(&lib, sha));
        lib.stage_select(&layouts::open(&build.card)?, &layouts::root_of(&build.card, &build.folder)?, for_)
    }

    /// Draws the picture of `of`, a stage of the player's or a layout, when that wasn't tried yet.
    fn draw(&self, lib: &Library, of: &str) {
        lib.draw_art(of, || {
            let stock = self.stock(lib.build())?;
            let layout = stock.layout(of).ok_or("This game has no such stage.")?;
            let bytes = layouts::open(&self.build(lib.build())?.card)?.read_file(&check::card_path(&stock.root, &layout.files[0])).map_err(|e| e.to_string())?;
            Ok((bytes, layout.place.hides))
        });
    }

    /// The stage select's pictures of the player's stages, and of the layouts they chose others for, for the page.
    /// `also`: a layout whose picture is drawn too.
    fn art(&self, build: &str, also: Option<&str>) -> Result<Value, String> {
        let lib = {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            self.library(build)
        };
        let mut all: Vec<&str> = lib.all().iter().map(|s| s.sha256.as_str()).chain(lib.chosen_layouts()).collect();
        all.extend(also.filter(|a| !all.contains(a)));
        let next = AtomicUsize::new(0);
        std::thread::scope(|on| {
            for _ in 0..DRAWERS {
                on.spawn(|| {
                    while let Some(of) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
                        self.draw(&lib, of);
                    }
                });
            }
        });
        let art: BTreeMap<&str, Art> = all.into_iter().map(|of| (of, lib.art(of))).collect();
        let shown = self.deps.assets.join("stages");
        for file in art.values().flat_map(|a| a.all.values().flatten()) {
            let to = shown.join(file);
            if !ppo_common::fs_stat::is_file(&to) {
                crate::library::write(&to, &std::fs::read(lib.art_path(file)).map_err(|e| e.to_string())?)?;
            }
        }
        Ok(json!({ "build": build, "folder": "stages", "of": art }))
    }

    fn change_art(&self, build: &str, of: &str, f: impl FnOnce(&mut Library) -> Result<(), String>) -> Result<Value, String> {
        let stock = self.stock(build)?;
        {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            let mut lib = self.library(build);
            if lib.get(of).is_none() && stock.layout(of).is_none() {
                return Err("No such stage".into());
            }
            f(&mut lib)?;
        }
        self.art(build, Some(of))
    }

    /// Changes when what [`Stages::card_files`] and [`Stages::stage_select`] give may.
    pub fn stamp(&self) -> String {
        let lib = self.library(PPLUS);
        let one = |(build, on): (&str, &BTreeMap<String, String>)| {
            let on = on.iter().map(|(l, s)| format!("{l}:{}", &s[..s.len().min(12)])).collect::<Vec<_>>().join(",");
            if build == PPLUS { on } else { format!("{build} {on}") }
        };
        let art = |build: &String| Some(self.library(build).art_stamp()).filter(|a| !a.is_empty()).map(|a| format!("{build} art {a}"));
        let arts = lib.builds().filter_map(art).collect::<Vec<_>>();
        lib.everywhere().into_iter().map(one).chain(arts).collect::<Vec<_>>().join(" ")
    }

    fn looked_dir(&self) -> PathBuf {
        stages_dir(&self.deps.user_data).join("looked")
    }

    fn looked(&self, key: &str) -> PathBuf {
        self.looked_dir().join(key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(100).collect::<String>())
    }

    /// What was found in the mod `key` before, for `build`.
    fn kept(&self, build: &str, key: &str) -> Option<Looked> {
        let dir = self.looked(key);
        let file = dir.join("found.json");
        let mut added: Added = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        let (stock, mut lib) = (self.stock(build).ok()?, Library::open(&dir, build));
        // (Under other rules the refused ones may be good now: the mod is looked at again.)
        if lib.recheck(&stock).ok()? {
            return None;
        }
        added.added = lib.all().to_vec();
        if let Ok(f) = std::fs::File::options().write(true).open(&file) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(Looked { key: key.into(), lib, added })
    }

    fn look(&self, build: &str, key: &str, file: &str, bytes: &[u8], from: &From, tell: &Telling) -> Result<Looked, String> {
        let stock = self.stock(build)?;
        let dir = self.looked(key);
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(&dir, build);
        let added = lib.add(&stock, stages_in(file, bytes)?, from, &|done, of| tell.checked(done, of))?;
        if added.added.is_empty() && added.refused.is_empty() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err("No stage found.".into());
        }
        crate::library::write(&dir.join("found.json"), &serde_json::to_vec(&added).map_err(|e| e.to_string())?)?;
        self.trim(&dir);
        Ok(Looked { key: key.into(), lib, added })
    }

    /// Takes the mods looked at longest ago out until the rest fit; `keep` stays.
    fn trim(&self, keep: &Path) {
        let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(self.looked_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| {
                let at = ppo_common::fs_stat::metadata(e.path().join("found.json")).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                (at, ppo_skins::texture_packs::measure(&e.path()).1, e.path())
            })
            .collect();
        all.sort();
        let mut total: u64 = all.iter().map(|a| a.1).sum();
        for (_, size, path) in all {
            if total <= MAX_LOOKED {
                break;
            }
            if path != keep && std::fs::remove_dir_all(&path).is_ok() {
                total -= size;
            }
        }
    }

    /// The stage `sha` of the player's, or of the mod `looked`, on `layout`, as the preview plays it: under the stage's
    /// own `.param`, so that no buttons are needed. The preview is Project+'s match, so another build's layout is put in
    /// the place of a stage there, with its code when that isn't the disc's.
    fn shown(&self, build: &str, sha: &str, looked: Option<&str>, layout: &str) -> Result<OnStage, String> {
        let stock = self.stock(build)?;
        let l = stock.layout(layout).ok_or("This game has no such stage.")?;
        let lib = looked.map_or_else(|| self.library(build), |key| Library::open(&self.looked(key), build));
        let skin = lib.get(sha).ok_or("No such stage")?;
        let bytes = std::fs::read(lib.path(sha)).map_err(|e| e.to_string())?;
        let vol = layouts::open(&self.build(build)?.card)?;
        let made = if skin.checks.online() { dressed(&stock.root, &vol, l, &bytes)? } else { instead(l, &bytes) };
        let mut files: Vec<CardFile> = made.into_iter().map(|(f, data)| CardFile { path: check::card_path(ROOT, &f), data }).collect();
        let (mut stage, mut base_param) = (l.stage, l.base_param.clone());
        if build != PPLUS {
            let pplus = self.stock(PPLUS)?;
            let at = pplus.layouts.iter().find(|p| p.stage == l.stage).or(pplus.layouts.first()).ok_or("This game has no such stage.")?;
            (stage, base_param) = (at.stage, at.base_param.clone());
            if let Ok(data) = vol.read_file(&format!("{}/module/{}", stock.root, l.module)) {
                files.push(CardFile { path: format!("{ROOT}/module/{}", l.module), data });
            }
        }
        files.push(CardFile { path: base_param, data: l.param.clone() });
        Ok(OnStage { stage: stage as u16, files })
    }
}

/// The stage files of a folder and those below it.
fn folder_stages(dir: &Path) -> Result<Vec<ArchiveFile>, String> {
    let (mut out, mut folders, mut seen, mut total) = (Vec::new(), vec![(dir.to_owned(), String::new())], 0, 0);
    while let Some((dir, base)) = folders.pop() {
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MAX_FOLDER {
                return Err("The file is too large.".into());
            }
            let path = format!("{base}{}", f.file_name().to_string_lossy());
            match f.file_type() {
                Ok(t) if t.is_dir() => folders.push((f.path(), format!("{path}/"))),
                Ok(t) if t.is_file() && check::wanted(&path, f.metadata().map_or(u64::MAX, |m| m.len())) => {
                    total += f.metadata().map_or(0, |m| m.len());
                    if total > check::MAX_UNPACKED {
                        return Err("The file is too large.".into());
                    }
                    out.push(ArchiveFile { data: std::fs::read(f.path()).map_err(|e| format!("{path}: {e}"))?, path });
                }
                _ => {}
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// What the Skins page brings in (ppo-skins bring_in.rs).
pub struct PageStages(pub Arc<Stages>);

fn values(added: Vec<StageSkin>) -> Vec<Value> {
    added.iter().map(|s| json!(s)).collect()
}

impl ppo_skins::bring_in::Stages for PageStages {
    fn import(&self, build: &str, path: &Path) -> Result<Vec<Value>, String> {
        let stem = if ppo_common::fs_stat::is_dir(path) { path.file_name() } else { path.file_stem() };
        let name = stem.unwrap_or_default().to_string_lossy().into_owned();
        let files = if ppo_common::fs_stat::is_dir(path) {
            folder_stages(path)?
        } else {
            if ppo_common::fs_stat::metadata(path).map_err(|e| e.to_string())?.len() > check::MAX_DOWNLOAD {
                return Err("The file is too large.".into());
            }
            stages_in(&path.file_name().unwrap_or_default().to_string_lossy(), &std::fs::read(path).map_err(|e| e.to_string())?)?
        };
        self.0.add(build, files, &From { name, author: None, source: SkinSource::File, picture: None }).map(values)
    }

    fn add(&self, build: &str, file: &str, bytes: &[u8], name: &str, author: Option<String>, source: SkinSource) -> Result<Vec<Value>, String> {
        self.0.add(build, stages_in(file, bytes)?, &From { name: name.into(), author, source, picture: None }).map(values)
    }
}

fn pplus() -> String {
    PPLUS.into()
}

/// (Each `build`: the one picked on the page.)
#[derive(Deserialize)]
struct BuildPayload {
    #[serde(default = "pplus")]
    build: String,
}
#[derive(Deserialize)]
struct ListingPayload {
    #[serde(default = "pplus")]
    build: String,
    #[serde(default)]
    search: Option<String>,
    page: u32,
    #[serde(default)]
    sort: ListingSort,
    #[serde(default)]
    featured: bool,
    /// Only those added since (seconds since 1970).
    #[serde(default)]
    since: Option<u64>,
}
#[derive(Clone, Deserialize)]
struct ModPayload {
    #[serde(default = "pplus")]
    build: String,
    id: String,
    name: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    picture: Option<String>,
    /// Only these of its stages.
    #[serde(default)]
    shas: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct IdPayload {
    #[serde(default = "pplus")]
    build: String,
    id: String,
}
#[derive(Deserialize)]
struct TurnPayload {
    #[serde(default = "pplus")]
    build: String,
    sha256: String,
    /// None: the stage it was made for, or every one it is on.
    #[serde(default)]
    layout: Option<String>,
    on: bool,
}
#[derive(Deserialize)]
struct ShaPayload {
    #[serde(default = "pplus")]
    build: String,
    sha256: String,
}
#[derive(Deserialize)]
struct PreviewPayload {
    #[serde(default = "pplus")]
    build: String,
    sha256: String,
    layout: String,
    /// The mod looked at that it is in.
    #[serde(default)]
    looked: Option<String>,
}

#[derive(Deserialize)]
struct ArtPayload {
    #[serde(default = "pplus")]
    build: String,
    /// The layout to draw a picture of too.
    #[serde(default)]
    layout: Option<String>,
}
/// (Each `of`: a stage of the player's by its sha256, or a layout.)
#[derive(Deserialize)]
struct ChoosePayload {
    #[serde(default = "pplus")]
    build: String,
    of: String,
    from: ArtFrom,
}
#[derive(Deserialize)]
struct UploadPayload {
    #[serde(default = "pplus")]
    build: String,
    of: String,
    path: PathBuf,
}

/// Runs what reads files off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, IpcError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| IpcError::new(e.to_string()))?.map_err(IpcError::new)
}

/// The mod `p`, downloaded and checked, or as it was found before. The page is told how it goes.
async fn look_at(stages: &Arc<Stages>, events: &Events, p: &ModPayload) -> Result<Looked, IpcError> {
    // (Not the skins' turn for a mod of the same number: a mod is one or the other.)
    let turn = turn_of(&p.id);
    let _turn = turn.lock().await;
    let looking = Looking(Telling::new(events, &p.id));
    let files = Gamebanana.files(&p.id).await.map_err(IpcError::new)?;
    let file = best_file(&files).ok_or_else(|| IpcError::new("This link only opens in a browser."))?.clone();
    // (Each build has its own: what one refused is not kept, and may fit another.)
    let of = if p.build == PPLUS { String::new() } else { format!("-{}", p.build) };
    let key = format!("{GAMEBANANA}-{}-{}{of}", p.id, file.id);
    let (s, k, b) = (stages.clone(), key.clone(), p.build.clone());
    if let Some(looked) = blocking(move || Ok(s.kept(&b, &k))).await? {
        looking.done();
        return Ok(looked);
    }
    looking.0.send(Some(0.0));
    let (t, size) = (looking.0.clone(), file.size);
    let on_bytes: OnBytes = Arc::new(move |here, of| t.downloaded(here, if of > 0 { of } else { size }));
    let got = Gamebanana.download(&file, check::MAX_DOWNLOAD, Some(on_bytes)).await.map_err(IpcError::new)?;
    let from = From { name: p.name.clone(), author: p.author.clone(), source: Gamebanana.source_of(&p.id, &file), picture: p.picture.clone() };
    let (s, t, b) = (stages.clone(), looking.0.clone(), p.build.clone());
    let looked = blocking(move || s.look(&b, &key, &file.name, &got.bytes, &from, &t)).await?;
    LOG.info(format!("Looked at {}: {} stages ({} refused)", looked.key, looked.added.added.len(), looked.added.refused.len()));
    looking.done();
    Ok(looked)
}

/// Registers the endpoints. `preview`: the skins'.
pub fn setup(registry: &mut Registry, events: Events, stages: &Arc<Stages>, preview: Arc<SkinPreviewService>) {
    {
        // (No game of this launcher runs yet.)
        let s = stages.clone();
        std::thread::spawn(move || s.library(PPLUS).tidy());
    }
    let s = stages.clone();
    registry.handle("stages_library", move |BuildPayload { build }| {
        let s = s.clone();
        blocking(move || s.change(&build, |_, _| Ok(())))
    });
    let s = stages.clone();
    registry.handle("stages_turn", move |TurnPayload { build, sha256, layout, on }| {
        let s = s.clone();
        blocking(move || {
            s.change(&build, |lib, stock| {
                let skin = lib.get(&sha256).ok_or("No such stage")?.clone();
                let of = match layout {
                    Some(layout) => vec![layout],
                    None if on => Vec::from_iter(lib.layout_for(&skin, stock)),
                    None => lib.on().iter().filter(|(_, sha)| **sha == sha256).map(|(l, _)| l.clone()).collect(),
                };
                of.iter().try_for_each(|l| lib.turn(&sha256, l, on))
            })
        })
    });
    let s = stages.clone();
    registry.handle("stages_remove", move |ShaPayload { build, sha256 }| {
        let s = s.clone();
        blocking(move || s.change(&build, |lib, _| lib.remove(&sha256)))
    });
    let s = stages.clone();
    registry.handle("stages_art", move |ArtPayload { build, layout }| {
        let s = s.clone();
        blocking(move || s.art(&build, layout.as_deref()))
    });
    let s = stages.clone();
    registry.handle("stages_chooseArt", move |ChoosePayload { build, of, from }| {
        let s = s.clone();
        blocking(move || s.change_art(&build, &of, |lib| lib.choose_art(&of, from)))
    });
    let s = stages.clone();
    registry.handle("stages_uploadArt", move |UploadPayload { build, of, path }| {
        let s = s.clone();
        blocking(move || {
            let file = std::fs::read(&path).map_err(|e| e.to_string())?;
            s.change_art(&build, &of, |lib| lib.upload_art(&of, &file))
        })
    });

    let checked = Arc::new(Checked::stages(&stages.deps.website, &stages.deps.user_data, check::CHECK_RULES));
    let known = checked.clone();
    registry.handle("stages_listing", move |ListingPayload { build, search, page, sort, featured, since }| {
        let checked = checked.clone();
        async move {
            let query = ListingQuery { section: Some(STAGES), search: search.unwrap_or_default(), sort, featured, since, ..Default::default() };
            let mut page = Gamebanana.list(&query, page).await.map_err(IpcError::new)?;
            checked.drop_hidden(&mut page.items).await;
            // (The list has what the checks say of Project+'s stages.)
            page.checked = build == PPLUS && checked.mark(&mut page.items, &Gamebanana).await;
            Ok(json!({ "page": page }))
        }
    });
    registry.handle("stages_item", move |IdPayload { build, id }| {
        let checked = known.clone();
        async move {
            let id = id.parse().map_err(|_| IpcError::new("Not a GameBanana mod"))?;
            let mut item = gamebanana_item(id).await.map_err(IpcError::new)?;
            if build == PPLUS {
                checked.mark(std::slice::from_mut(&mut item), &Gamebanana).await;
            }
            Ok(json!({ "item": item }))
        }
    });

    let (s, e) = (stages.clone(), events.clone());
    registry.handle("stages_look", move |p: ModPayload| {
        let (s, e) = (s.clone(), e.clone());
        async move {
            let Looked { key, added, .. } = look_at(&s, &e, &p).await?;
            let layouts = blocking(move || s.stock(&p.build)).await?;
            Ok(json!({ "key": key, "added": added.added, "refused": added.refused, "layouts": layouts.layouts }))
        }
    });
    let installs = Installs::default();
    let (s, e, i) = (stages.clone(), events, installs.clone());
    registry.handle("stages_install", move |p: ModPayload| {
        let (s, e) = (s.clone(), e.clone());
        let (i, cancelled) = (i.clone(), i.begin(&p.id));
        async move {
            let Some(looked) = i.unless_cancelled(&p.id, cancelled, look_at(&s, &e, &p)).await else {
                return Ok(json!({ "installed": null }));
            };
            let looked = looked?;
            blocking(move || {
                let mut added = Vec::new();
                let library = s.change(&p.build, |lib, stock| {
                    let had: Vec<String> = lib.all().iter().map(|s| s.sha256.clone()).collect();
                    added = lib.take(&looked.lib, p.shas.as_deref())?;
                    let new: Vec<StageSkin> = added.iter().filter(|s| !had.contains(&s.sha256)).cloned().collect();
                    Stages::turn_on(lib, stock, &new)
                })?;
                LOG.info(format!("Installed {}: {} stages", looked.key, added.len()));
                Ok(json!({ "installed": { "added": added, "refused": looked.added.refused, "library": library } }))
            })
            .await
        }
    });
    registry.handle("stages_cancel", move |IdPayload { id, .. }| {
        installs.cancel(&id);
        async move { Ok(Success::OK) }
    });

    let s = stages.clone();
    registry.handle("stages_preview", move |PreviewPayload { build, sha256, layout, looked }| {
        let (s, preview) = (s.clone(), preview.clone());
        async move {
            let what = format!("{sha256} on {layout}");
            let on = blocking(move || s.shown(&build, &sha256, looked.as_deref(), &layout)).await?;
            let shown = preview.show_on(SkinPreviewRequest { kind: 0, slot: 0, file: None }, Some(on)).await;
            Ok(match shown {
                Ok(url) => json!({ "ok": true, "url": url }),
                Err(error) => {
                    if error != SUPERSEDED {
                        LOG.warn(format!("Preview of {what} failed: {error}"));
                    }
                    json!({ "ok": false, "error": error })
                }
            })
        }
    });
}

