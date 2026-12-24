//! The Stages tab's endpoints, and the files a game's start puts on its card ([`Stages::card_files`]).

use crate::check::{self, dressed, instead, stages_in};
use crate::layouts::{self, Stock};
use crate::library::{stages_dir, Added, For, From, Library, StageSkin};
use ppo_core::Scope;
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use ppo_mod_pack::sources::OnBytes;
use ppo_skins::card_overlay::{CardFile, VirtualFile};
use ppo_skins::checked::Checked;
use ppo_skins::import::ArchiveFile;
use ppo_skins::installs::{turn_of, Installs, Looking, Telling};
use ppo_skins::library::SkinSource;
use ppo_skins::library_setup::best_file;
use ppo_skins::listing::{gamebanana_item, Gamebanana, ListingQuery, ListingSort, SkinListing, GAMEBANANA, STAGES};
use ppo_skins::preview_service::{OnStage, SkinPreviewService, SUPERSEDED};
use ppo_skins::types::SkinPreviewRequest;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const LOG: Scope = Scope::new("stages");
/// Project+'s files on its card, the one build whose stages take skins.
pub const ROOT: &str = "/Project+/pf";
/// The mods looked at that are kept, all of them together.
const MAX_LOOKED: u64 = 256 << 20;
/// The files looked at in a folder that is imported.
const MAX_FOLDER: usize = 20_000;

pub struct StagesSetup {
    pub user_data: PathBuf,
    /// The launcher's Project+ card.
    pub card: Arc<dyn Fn() -> PathBuf + Send + Sync>,
    /// The website's address (the list of checked mods).
    pub website: String,
}

type Stamp = (PathBuf, u64, Option<SystemTime>);

pub struct Stages {
    deps: StagesSetup,
    /// The build's own stages as they were read, until the card changes.
    stock: Mutex<Option<(Stamp, Arc<Stock>)>>,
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

    fn stock(&self) -> Result<Arc<Stock>, String> {
        let card = (self.deps.card)();
        let meta = ppo_common::fs_stat::metadata(&card).map_err(|_| "Project+'s SD card is not set up yet. Play once, then try again.".to_string())?;
        let stamp = (card.clone(), meta.len(), meta.modified().ok());
        let mut last = self.stock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, known)) = last.as_ref().filter(|(s, _)| *s == stamp) {
            return Ok(known.clone());
        }
        let start = std::time::Instant::now();
        let read = Arc::new(Stock::read(&card, ROOT)?);
        LOG.info(format!("{} layouts read in {:?}", read.layouts.len(), start.elapsed()));
        *last = Some((stamp, read.clone()));
        Ok(read)
    }

    fn library(&self) -> Library {
        Library::open(&stages_dir(&self.deps.user_data))
    }

    /// Changes the library, and answers what the page shows of it.
    fn change(&self, f: impl FnOnce(&mut Library, &Stock) -> Result<(), String>) -> Result<Value, String> {
        let stock = self.stock()?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library();
        lib.recheck(&stock)?;
        f(&mut lib, &stock)?;
        Ok(json!({ "layouts": stock.layouts, "skins": lib.all(), "on": lib.on() }))
    }

    /// New ones show at once, each on the first stage it fits that shows none of the player's yet.
    fn turn_on(lib: &mut Library, stock: &Stock, new: &[StageSkin]) -> Result<(), String> {
        for s in new {
            if let Some(layout) = lib.layout_for(s, stock).filter(|l| !lib.on().contains_key(l)) {
                lib.turn(&s.sha256, &layout, true)?;
            }
        }
        Ok(())
    }

    fn add(&self, files: Vec<ArchiveFile>, from: &From) -> Result<Vec<StageSkin>, String> {
        let stock = self.stock()?;
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library();
        let had: Vec<String> = lib.all().iter().map(|s| s.sha256.clone()).collect();
        let Added { added, refused } = lib.add(&stock, files, from, &|_, _| {})?;
        if added.is_empty() && !refused.is_empty() {
            return Err("This stage doesn't fit any stage of the game.".into());
        }
        let new: Vec<StageSkin> = added.iter().filter(|s| !had.contains(&s.sha256)).cloned().collect();
        Stages::turn_on(&mut lib, &stock, &new)?;
        Ok(added)
    }

    /// The files of the skins that are on, for a game's start.
    pub fn card_files(&self, card: &Path, for_: For) -> Result<Vec<VirtualFile>, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let lib = self.library();
        if lib.on().is_empty() {
            return Ok(Vec::new());
        }
        lib.card_files(card, ROOT, for_)
    }

    /// Changes when what [`Stages::card_files`] gives may.
    pub fn stamp(&self) -> String {
        let lib = self.library();
        lib.on().iter().map(|(l, s)| format!("{l}:{}", &s[..s.len().min(12)])).collect::<Vec<_>>().join(",")
    }

    fn looked_dir(&self) -> PathBuf {
        stages_dir(&self.deps.user_data).join("looked")
    }

    fn looked(&self, key: &str) -> PathBuf {
        self.looked_dir().join(key.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(100).collect::<String>())
    }

    /// What was found in the mod `key` before.
    fn kept(&self, key: &str) -> Option<Looked> {
        let dir = self.looked(key);
        let file = dir.join("found.json");
        let mut added: Added = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        let (stock, mut lib) = (self.stock().ok()?, Library::open(&dir));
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

    fn look(&self, key: &str, file: &str, bytes: &[u8], from: &From, tell: &Telling) -> Result<Looked, String> {
        let stock = self.stock()?;
        let dir = self.looked(key);
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::open(&dir);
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
    /// own `.param`, so that no buttons are needed.
    fn shown(&self, sha: &str, looked: Option<&str>, layout: &str) -> Result<OnStage, String> {
        let stock = self.stock()?;
        let l = stock.layout(layout).ok_or("This game has no such stage.")?;
        let lib = looked.map_or_else(|| self.library(), |key| Library::open(&self.looked(key)));
        let skin = lib.get(sha).ok_or("No such stage")?;
        let bytes = std::fs::read(lib.path(sha)).map_err(|e| e.to_string())?;
        let made = if skin.checks.online() { dressed(ROOT, &layouts::open(&(self.deps.card)())?, l, &bytes)? } else { instead(l, &bytes) };
        let mut files: Vec<CardFile> = made.into_iter().map(|(f, data)| CardFile { path: check::card_path(ROOT, &f), data }).collect();
        files.push(CardFile { path: l.base_param.clone(), data: l.param.clone() });
        Ok(OnStage { stage: l.stage as u16, files })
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
                Ok(t) if t.is_file() && check::wanted(&path, 0) => {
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
    fn import(&self, path: &Path) -> Result<Vec<Value>, String> {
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
        self.0.add(files, &From { name, author: None, source: SkinSource::File, picture: None }).map(values)
    }

    fn add(&self, file: &str, bytes: &[u8], name: &str, author: Option<String>, source: SkinSource) -> Result<Vec<Value>, String> {
        self.0.add(stages_in(file, bytes)?, &From { name: name.into(), author, source, picture: None }).map(values)
    }
}

#[derive(Deserialize)]
struct ListingPayload {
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
    id: String,
}
#[derive(Deserialize)]
struct TurnPayload {
    sha256: String,
    /// None: the stage it was made for, or every one it is on.
    #[serde(default)]
    layout: Option<String>,
    on: bool,
}
#[derive(Deserialize)]
struct ShaPayload {
    sha256: String,
}
#[derive(Deserialize)]
struct PreviewPayload {
    sha256: String,
    layout: String,
    /// The mod looked at that it is in.
    #[serde(default)]
    looked: Option<String>,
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
    let key = format!("{GAMEBANANA}-{}-{}", p.id, file.id);
    let (s, k) = (stages.clone(), key.clone());
    if let Some(looked) = blocking(move || Ok(s.kept(&k))).await? {
        looking.done();
        return Ok(looked);
    }
    looking.0.send(Some(0.0));
    let (t, size) = (looking.0.clone(), file.size);
    let on_bytes: OnBytes = Arc::new(move |here, of| t.downloaded(here, if of > 0 { of } else { size }));
    let got = Gamebanana.download(&file, check::MAX_DOWNLOAD, Some(on_bytes)).await.map_err(IpcError::new)?;
    let from = From { name: p.name.clone(), author: p.author.clone(), source: Gamebanana.source_of(&p.id, &file), picture: p.picture.clone() };
    let (s, t) = (stages.clone(), looking.0.clone());
    let looked = blocking(move || s.look(&key, &file.name, &got.bytes, &from, &t)).await?;
    LOG.info(format!("Looked at {}: {} stages ({} refused)", looked.key, looked.added.added.len(), looked.added.refused.len()));
    looking.done();
    Ok(looked)
}

/// Registers the endpoints. `preview`: the skins'.
pub fn setup(registry: &mut Registry, events: Events, stages: &Arc<Stages>, preview: Arc<SkinPreviewService>) {
    {
        // (No game of this launcher runs yet.)
        let s = stages.clone();
        std::thread::spawn(move || s.library().tidy());
    }
    let s = stages.clone();
    registry.handle("stages_library", move |_: Empty| {
        let s = s.clone();
        blocking(move || s.change(|_, _| Ok(())))
    });
    let s = stages.clone();
    registry.handle("stages_turn", move |TurnPayload { sha256, layout, on }| {
        let s = s.clone();
        blocking(move || {
            s.change(|lib, stock| {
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
    registry.handle("stages_remove", move |ShaPayload { sha256 }| {
        let s = s.clone();
        blocking(move || s.change(|lib, _| lib.remove(&sha256)))
    });

    let checked = Arc::new(Checked::stages(&stages.deps.website, &stages.deps.user_data, check::CHECK_RULES));
    let known = checked.clone();
    registry.handle("stages_listing", move |ListingPayload { search, page, sort, featured, since }| {
        let checked = checked.clone();
        async move {
            let query = ListingQuery { section: Some(STAGES), search: search.unwrap_or_default(), sort, featured, since, ..Default::default() };
            let mut page = Gamebanana.list(&query, page).await.map_err(IpcError::new)?;
            page.checked = checked.mark(&mut page.items, &Gamebanana).await;
            Ok(json!({ "page": page }))
        }
    });
    registry.handle("stages_item", move |IdPayload { id }| {
        let checked = known.clone();
        async move {
            let id = id.parse().map_err(|_| IpcError::new("Not a GameBanana mod"))?;
            let mut item = gamebanana_item(id).await.map_err(IpcError::new)?;
            checked.mark(std::slice::from_mut(&mut item), &Gamebanana).await;
            Ok(json!({ "item": item }))
        }
    });

    let (s, e) = (stages.clone(), events.clone());
    registry.handle("stages_look", move |p: ModPayload| {
        let (s, e) = (s.clone(), e.clone());
        async move {
            let Looked { key, added, .. } = look_at(&s, &e, &p).await?;
            let layouts = blocking(move || s.stock()).await?;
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
                let library = s.change(|lib, stock| {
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
    registry.handle("stages_cancel", move |IdPayload { id }| {
        installs.cancel(&id);
        async move { Ok(Success::OK) }
    });

    let s = stages.clone();
    registry.handle("stages_preview", move |PreviewPayload { sha256, layout, looked }| {
        let (s, preview) = (s.clone(), preview.clone());
        async move {
            let what = format!("{sha256} on {layout}");
            let on = blocking(move || s.shown(&sha256, looked.as_deref(), &layout)).await?;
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

