//! Built-in games (docs/design/play-anything.md): what the catalog offers, what is
//! on this computer, and the one download that gets a game or brings it up to date.
//!
//! A game lives in `<games>/<id>/`: `installed.json` (what release its files are), `launcher/<the
//! launcher's own name>`, `sd.raw`, and `save/data/` (the catalog's save of it, its makers' own,
//! when the catalog has one). `installed.json` is written with `complete: false` before its files
//! are touched and `complete: true` after, so a download that stopped (a cancel, a crash, the
//! power) is seen as one and carried on. A game the player added themselves that is a catalog game
//! file for file is that game, used where its files are (`own` in `installed.json`): nothing is
//! downloaded or copied, and it takes the catalog game's row.
//!
//! One download runs at a time: installs take a fair (first come, first served) lock in the order
//! they were asked.

use crate::abort::{Controller, Signal};
use crate::card_files::{assemble_from_files, parse_card_files, AssembleFromFiles, AssembleSource, CardFiles};
use crate::catalog::{catalog_game_name, is_game_id, parse_catalog, parse_catalog_home, parse_catalog_icons, parse_catalog_training, resolve_url};
use crate::error::{GamesError, GamesResult};
use crate::pack::{assemble_card, http_range_fetch, parse_index, plain_card_index, sha256_hex, AssembleCard, PackIndex, PackProgress, ProgressPhase, RangeFetch, STALL_MS};
use crate::types::{
    CardCodeset, CatalogGame, CatalogHome, CatalogIcon, CatalogSource, CatalogTraining, CatalogStatus, EntryStatus, GameEntry, GameJob, GameOnDisk, GamesState, GamesStateError, InstalledGame, JobPhase,
    KeptRelease, ReleaseOnDisk, StoreFile, StoreFileSha,
};
use futures::future::BoxFuture;
use ppo_common::{js, node_path};
use ppo_dolphin_install::fetch::{Fetch, Request};
use ppo_dolphin_install::remote_zip::{extract_large_entry, extract_remote_entries, open_remote_zip, readable_method, ExtractItem, ExtractLargeEntry, ExtractRemoteEntries, LargePhase, OpenRemoteZip};
use ppo_dolphin_install::sd_card_in_place::forget_card_in_place;
use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const GAMES_FOLDER: &str = "games";
const INSTALLED_NAME: &str = "installed.json";
const SAVE_FOLDER: &str = "save";
/// A game's older releases, kept for replays: `releases/<release's folder>/`.
const RELEASES_FOLDER: &str = "releases";
const CATALOG_CACHE_NAME: &str = "catalog.json";
/// A catalog read less than this long ago is not read again by a plain look.
const CATALOG_FRESH_MS: f64 = 60_000.0;
const CATALOG_TIMEOUT_MS: u64 = 15_000;
/// A makers' download that stops is opened again and goes on, this many times, while each try gets further.
const SOURCE_TRIES: u32 = 3;

/// A release's folder name: its name in lowercase letters, digits and dots (games.py's `slug`).
pub fn release_folder(release: &str) -> String {
    let lower = release.to_lowercase();
    let mut out = String::new();
    let mut in_run = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('-');
            in_run = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "release".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// A catalog game's newest release, as the catalog has it now (what a mod plays online on).
///
/// TODO(port): defined here for the same reason as `CardCodeset` (ppo-dolphin-mods depends on this crate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogNewest {
    pub release: String,
    /// The card roots of its older releases.
    pub older_roots: Vec<String>,
}

/// The player's own copy of a game: its two files (its card alone, for a card-only game).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFiles {
    pub launcher_path: Option<String>,
    pub sd_path: String,
}

type Fut<T> = BoxFuture<'static, T>;

/// Where the games store keeps its games and how it reaches the network.
#[derive(Clone)]
pub struct GamesOptions {
    /// `<game files>/games`. It can move with the game files: asked for each time.
    pub root: Arc<dyn Fn() -> String + Send + Sync>,
    pub catalog_url: String,
    /// `None`: Node's fetch.
    pub fetch: Option<Arc<dyn Fetch>>,
    /// Fetches a stretch of a pack; tests give their own.
    pub fetch_range: Option<RangeFetch>,
    /// Free bytes on the disk `folder` is on; None when it can't be told.
    pub free_bytes: Option<Arc<dyn Fn(String) -> Fut<Option<f64>> + Send + Sync>>,
    pub log: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub on_change: Option<Arc<dyn Fn(GamesState) + Send + Sync>>,
    /// After a game was installed, updated or removed: the games on this computer (`removed`: the
    /// one Delete locally took off).
    pub on_installed: Option<Arc<dyn Fn(Vec<InstalledGame>, Option<String>) -> Fut<GamesResult<()>> + Send + Sync>>,
    /// A copy of the game the player added themselves, file for file, still on this computer.
    pub own_copy: Option<Arc<dyn Fn(CatalogGame) -> Fut<GamesResult<Option<OwnFiles>>> + Send + Sync>>,
    /// The cards of the player's own copies of the game they added (Other Games), which its download
    /// copies the pieces they have from (bug #670). Only read.
    pub player_cards: Option<Arc<dyn Fn(CatalogGame) -> Fut<GamesResult<Vec<String>>> + Send + Sync>>,
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
}

impl GamesOptions {
    pub fn new(root: impl Fn() -> String + Send + Sync + 'static, catalog_url: impl Into<String>) -> Self {
        GamesOptions {
            root: Arc::new(root),
            catalog_url: catalog_url.into(),
            fetch: None,
            fetch_range: None,
            free_bytes: None,
            log: None,
            on_change: None,
            on_installed: None,
            own_copy: None,
            player_cards: None,
            now: None,
        }
    }
}

#[derive(Default)]
struct St {
    catalog: Option<Vec<CatalogGame>>,
    icons: Vec<CatalogIcon>,
    home: Option<CatalogHome>,
    training: Option<CatalogTraining>,
    catalog_at: f64,
    catalog_ok: bool,
    /// The last catalog answer's `ETag` and `Last-Modified`, asked with again: an unchanged catalog answers 304.
    catalog_validators: Vec<(&'static str, String)>,
    job: Option<GameJob>,
    abort: Option<Controller>,
    queued: Vec<Queued>,
    /// The next [`Queued::token`].
    queued_made: u64,
    /// The game an install call has the turn for, from before its download to after Other Games has it (the
    /// job ends before that): until then it is not whole for a call waiting its turn.
    turn_of: Option<String>,
    error: Option<GamesStateError>,
    last_emit: f64,
}

/// An id in `this.queued`: the value as the page sent it (the queue keeps it, and the state lists
/// it so), and which push it was (an object is found again by `indexOf` only as itself).
#[derive(Clone)]
struct Queued {
    id: JsValue,
    token: u64,
}

impl Queued {
    /// An object: `===` and `SameValueZero` take it as itself only. (A BigInt is a value.)
    fn is_object(&self) -> bool {
        match &self.id {
            JsValue::Array(_) | JsValue::Object(_) | JsValue::Date(_) => true,
            JsValue::Other(tagged) => tagged.get("$ppo").and_then(serde_json::Value::as_str) != Some("bigint"),
            _ => false,
        }
    }

    /// `this === that` (`nan_is_itself`: `SameValueZero`, as a `Set` compares).
    fn same(&self, that: &Queued, nan_is_itself: bool) -> bool {
        if self.is_object() || that.is_object() {
            return self.token == that.token;
        }
        match (&self.id, &that.id) {
            (JsValue::Number(a), JsValue::Number(b)) => a == b || (nan_is_itself && a.is_nan() && b.is_nan()),
            (JsValue::Other(a), JsValue::Other(b)) => a.get("v") == b.get("v"),
            (a, b) => a == b,
        }
    }

    /// `q !== this.job?.id`: a job's id is a text; no job is undefined.
    fn is_job(&self, job: Option<&GameJob>) -> bool {
        match (job, &self.id) {
            (Some(job), JsValue::String(id)) => *id == job.id,
            (None, JsValue::Undefined) => true,
            _ => false,
        }
    }
}

struct Inner {
    options: Mutex<GamesOptions>,
    st: Mutex<St>,
    running: tokio::sync::Mutex<()>,
    /// Counts the installs that ended: a call waiting its turn looks whether its game is whole now
    /// (another call for it got it), rather than waiting behind other games' downloads.
    installs_ended: tokio::sync::watch::Sender<u64>,
}

/// An `installed.json`, as read (any other keys it has are kept when it is written again).
#[derive(Debug, Clone)]
struct Record(JsObject);

/// A field of `installed.json` that is a text, else none. Not `String(v)` (ppo-common's
/// `js_payload::string_of`), on purpose: a record is taken only when its `release` is a text, and
/// the fields are used as the texts the launcher wrote there.
fn string_of(v: Option<&JsValue>) -> Option<String> {
    match v {
        Some(JsValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn truthy(v: Option<&JsValue>) -> bool {
    v.is_some_and(JsValue::truthy)
}

impl Record {
    fn release(&self) -> String {
        string_of(self.0.get("release")).unwrap_or_default()
    }
    fn name(&self) -> String {
        string_of(self.0.get("name")).unwrap_or_default()
    }
    /// `launcherName` (a text, or null).
    fn launcher_name(&self) -> Option<String> {
        string_of(self.0.get("launcherName"))
    }
    fn complete(&self) -> bool {
        truthy(self.0.get("complete"))
    }
    fn own(&self) -> Option<OwnFiles> {
        if !truthy(self.0.get("own")) {
            return None;
        }
        let own = self.0.get("own")?.as_object()?;
        Some(OwnFiles { launcher_path: string_of(own.get("launcherPath")), sd_path: string_of(own.get("sdPath")).unwrap_or_default() })
    }
    fn card_root(&self) -> Option<String> {
        string_of(self.0.get("cardRoot")).filter(|s| !s.is_empty())
    }
    fn card_codes(&self) -> Option<CardCodeset> {
        let o = self.0.get("cardCodes").filter(|v| v.truthy())?.as_object()?;
        Some(CardCodeset { gct: string_of(o.get("gct")).unwrap_or_default(), config: string_of(o.get("config")) })
    }
    fn save(&self) -> Option<String> {
        string_of(self.0.get("save"))
    }
    fn to_json(&self) -> String {
        js_json::stringify_pretty(&JsValue::Object(self.0.clone()), 2).unwrap_or_default()
    }
}

fn card_codes_value(codes: &CardCodeset) -> JsValue {
    let mut o = JsObject::new();
    o.set("gct", JsValue::String(codes.gct.clone()));
    o.set("config", codes.config.clone().map_or(JsValue::Null, JsValue::String));
    JsValue::Object(o)
}

/// A new record: `{ id, name, release, launcherName, cardRoot?, cardCodes?, ...extra }`.
fn new_record(id: &str, name: &str, release: &str, launcher_name: Option<&str>, card_root: Option<&str>, card_codes: Option<&CardCodeset>) -> JsObject {
    let mut o = JsObject::new();
    o.set("id", JsValue::String(id.into()));
    o.set("name", JsValue::String(name.into()));
    o.set("release", JsValue::String(release.into()));
    o.set("launcherName", launcher_name.map_or(JsValue::Null, |n| JsValue::String(n.into())));
    if let Some(root) = card_root {
        o.set("cardRoot", JsValue::String(root.into()));
    }
    if let Some(codes) = card_codes {
        o.set("cardCodes", card_codes_value(codes));
    }
    o
}

/// Where a game's files come from: one of its makers' downloads, or our store.
#[derive(Clone)]
enum Route {
    Source(CatalogSource),
    Store,
}

fn host(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{h}:{p}"),
            (Some(h), None) => h.to_owned(),
            _ => String::new(),
        },
        Err(_) => url.to_owned(),
    }
}

fn describe_route(route: &Route) -> String {
    match route {
        Route::Store => "our store".to_owned(),
        Route::Source(source) => host(source.url()),
    }
}

async fn stat(path: &str) -> Option<std::fs::Metadata> {
    ppo_common::fs_stat::metadata_async(path).await.ok()
}

async fn is_file(path: &str) -> bool {
    stat(path).await.is_some_and(|m| m.is_file())
}

async fn is_directory(path: &str) -> bool {
    stat(path).await.is_some_and(|m| m.is_dir())
}

async fn size_of(path: &str) -> Option<u64> {
    stat(path).await.map(|m| m.len())
}

/// The folders in `dir` (readdir withFileTypes, `isDirectory()`), in readdir's order
/// (`ppo_common::node_fs::sort_as_readdir`).
async fn dirs_in(dir: &str) -> GamesResult<Vec<String>> {
    let d = dir.to_owned();
    crate::file::blocking(move || {
        let entries = std::fs::read_dir(&d).map_err(|e| crate::error::io(&e, "scandir", &d))?;
        let mut out = Vec::new();
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                out.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        ppo_common::node_fs::sort_as_readdir(&mut out, |n| n);
        Ok(out)
    })
    .await
}

/// The bytes of the files under `dir` (0 when it is not there).
fn dir_bytes_sync(dir: &str) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for e in entries.flatten() {
        let p = node_path::join(&[dir, &e.file_name().to_string_lossy()]);
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            total += dir_bytes_sync(&p);
        } else {
            total += ppo_common::fs_stat::metadata(&p).map_or(0, |m| m.len());
        }
    }
    total
}

async fn dir_bytes(dir: &str) -> u64 {
    let d = dir.to_owned();
    crate::file::blocking(move || dir_bytes_sync(&d)).await
}

async fn sha256_file(file: &str) -> Option<String> {
    let f = file.to_owned();
    crate::file::blocking(move || std::fs::read(&f).ok().map(|data| sha256_hex(&data))).await
}

async fn read_text(file: &str) -> Option<String> {
    let bytes = tokio::fs::read(file).await.ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

async fn write_file(file: &str, data: impl AsRef<[u8]>) -> GamesResult<()> {
    tokio::fs::write(file, data).await.map_err(|e| crate::error::io(&e, "open", file))
}

async fn mkdir_p(dir: &str) -> GamesResult<()> {
    ppo_common::fs_stat::create_dir_all_async(dir).await.map_err(|e| crate::error::io(&e, "mkdir", dir))
}

/// `rm(path, { recursive: true, force: true })` (a file, or a folder and everything in it), libuv's
/// calls (ppo-common's `node_fs::rm`): a file another program holds open shared for delete is left
/// pending (its folder's rmdir then fails), one held without it is EBUSY.
async fn rm_rf(path: &str) -> GamesResult<()> {
    Ok(ppo_common::node_fs::rm(path, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await?)
}

/// `rm(file, { force: true })`: a file (a folder is refused, as Node's ERR_FS_EISDIR), as [`rm_rf`].
async fn rm_file(path: &str) -> GamesResult<()> {
    Ok(ppo_common::node_fs::rm(path, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await?)
}

fn resolve(p: &str) -> String {
    node_path::resolve(&[p])
}

/// The launcher file a download writes, whoever's it is (a game's or an older release's).
#[derive(Clone)]
struct LauncherFile {
    bytes: u64,
    sha256: String,
    url: Option<String>,
}

/// What `fromList` takes of a game or an older release.
struct ListGame<'a> {
    id: &'a str,
    name: &'a str,
    release: &'a str,
    launcher: Option<LauncherFile>,
    card_bytes: u64,
}

struct Paths<'a> {
    launcher_path: Option<&'a str>,
    sd_path: &'a str,
    local: &'a [String],
    fetch_range: &'a RangeFetch,
    signal: &'a Signal,
}

#[derive(Clone)]
pub struct Games(Arc<Inner>);

impl Games {
    pub fn new(options: GamesOptions) -> Self {
        Games(Arc::new(Inner {
            options: Mutex::new(options),
            st: Mutex::new(St::default()),
            running: tokio::sync::Mutex::new(()),
            installs_ended: tokio::sync::watch::Sender::new(0),
        }))
    }

    fn opts(&self) -> GamesOptions {
        self.0.options.lock().unwrap().clone()
    }

    /// Changes the options (the tests change `fetchRange` and `ownCopy` of a running store).
    pub fn set_options(&self, change: impl FnOnce(&mut GamesOptions)) {
        change(&mut self.0.options.lock().unwrap());
    }

    fn st(&self) -> std::sync::MutexGuard<'_, St> {
        self.0.st.lock().unwrap()
    }

    fn log(&self, message: String) {
        if let Some(log) = self.opts().log {
            log(message);
        }
    }

    fn now(&self) -> f64 {
        match self.opts().now {
            Some(now) => now(),
            None => js::date_now(),
        }
    }

    fn root(&self) -> String {
        (self.opts().root)()
    }

    pub fn folder(&self, id: &str) -> String {
        node_path::join(&[&self.root(), id])
    }

    fn fetch_range(&self) -> RangeFetch {
        let o = self.opts();
        o.fetch_range.unwrap_or_else(|| http_range_fetch(o.fetch.clone(), None, STALL_MS))
    }

    async fn on_installed(&self, games: Vec<InstalledGame>, removed: Option<String>) -> GamesResult<()> {
        match self.opts().on_installed {
            Some(f) => f(games, removed).await,
            None => Ok(()),
        }
    }

    /// The catalog: read again when `refresh` or when the last read is old; the last good one when it can't be.
    async fn read_catalog(&self, refresh: bool) -> Vec<CatalogGame> {
        {
            let st = self.st();
            if let Some(catalog) = &st.catalog {
                if !refresh && self.now() - st.catalog_at < CATALOG_FRESH_MS {
                    return catalog.clone();
                }
            }
        }
        let o = self.opts();
        let cache = node_path::join(&[&self.root(), CATALOG_CACHE_NAME]);
        let result: GamesResult<()> = async {
            let fetch: &dyn Fetch = match &o.fetch {
                Some(f) => f.as_ref(),
                None => &NoStoreFetch,
            };
            // `{ signal: AbortSignal.timeout(15 s), cache: "no-store" }`: a stand-in fetch is given the cache mode as
            // the two headers undici asks with; Node's (NoStoreFetch) is given the mode itself.
            let mut headers: Vec<(&'static str, String)> = vec![("pragma", "no-cache".into()), ("cache-control", "no-cache".into())];
            // The catalog this run already read is asked for only if it changed (board card, 2026-12-15: it was
            // downloaded whole every 5 min while Home shows); the site answers 304 with nothing when it didn't.
            headers.extend(self.st().catalog_validators.iter().cloned());
            let read = async {
                let response = fetch.fetch(Request { url: &o.catalog_url, headers: &headers, signal: None }).await?;
                if response.status == 304 {
                    return Ok(None);
                }
                if !response.ok() {
                    return Err(GamesError::error(format!("HTTP {}", response.status)));
                }
                let validators: Vec<(&'static str, String)> =
                    [("if-none-match", "etag"), ("if-modified-since", "last-modified")].into_iter().filter_map(|(ask, said)| Some((ask, response.header(said)?))).collect();
                Ok(Some((response.text().await?, validators)))
            };
            let answer = match tokio::time::timeout(Duration::from_millis(CATALOG_TIMEOUT_MS), read).await {
                Ok(answer) => answer?,
                Err(_) => return Err(GamesError::named("TimeoutError", "The operation was aborted due to timeout")),
            };
            let Some((text, validators)) = answer else {
                // Not modified: the catalog read before stands (only asked so once one was read).
                self.st().catalog_ok = true;
                return Ok(());
            };
            let catalog = parse_catalog(&text, &o.catalog_url)?;
            {
                let mut st = self.st();
                st.catalog = Some(catalog);
                st.icons = parse_catalog_icons(&text, &o.catalog_url);
                st.home = parse_catalog_home(&text);
                st.training = parse_catalog_training(&text, &o.catalog_url);
                st.catalog_ok = true;
                st.catalog_validators = validators;
            }
            let kept = format!("{{\"url\":{},\"text\":{}}}", js::json_string(&o.catalog_url), js::json_string(&text));
            // Written only when it holds something else (the same catalog served without validators).
            if read_text(&cache).await.as_deref() != Some(kept.as_str()) {
                mkdir_p(&self.root()).await?;
                write_file(&cache, kept).await?;
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            let have = {
                let mut st = self.st();
                st.catalog_ok = false;
                st.catalog.is_some()
            };
            if !have {
                // The catalog as last read, so the games already here still have their names and pictures.
                let kept = read_text(&cache).await.and_then(|t| js_json::parse(&t).ok());
                let parsed = kept.as_ref().and_then(|k| {
                    let text = string_of(k.get("text"))?;
                    let url = string_of(k.get("url"))?;
                    let catalog = parse_catalog(&text, &url).ok()?;
                    Some((catalog, parse_catalog_icons(&text, &url), parse_catalog_home(&text), parse_catalog_training(&text, &url)))
                });
                let mut st = self.st();
                match parsed {
                    Some((catalog, icons, home, training)) => {
                        st.catalog = Some(catalog);
                        st.icons = icons;
                        st.home = home;
                        st.training = training;
                    }
                    None => st.catalog = Some(Vec::new()),
                }
            }
            self.log(format!("the list of games could not be read from {}: {err}", o.catalog_url));
        }
        let now = self.now();
        let mut st = self.st();
        st.catalog_at = now;
        st.catalog.clone().unwrap_or_default()
    }

    async fn record(&self, id: &str) -> Option<Record> {
        let text = read_text(&node_path::join(&[&self.folder(id), INSTALLED_NAME])).await?;
        let JsValue::Object(v) = js_json::parse(&text).ok()? else {
            return None;
        };
        let release_ok = matches!(v.get("release"), Some(JsValue::String(_)));
        let launcher_ok = matches!(v.get("launcherName"), Some(JsValue::String(_)) | Some(JsValue::Null));
        (release_ok && launcher_ok).then_some(Record(v))
    }

    /// A game's files: the player's own copy's, else under `<games>/<id>/`.
    fn files_of(&self, id: &str, record: &Record) -> OwnFiles {
        record.own().unwrap_or_else(|| self.paths(id, record.launcher_name().as_deref()))
    }

    /// Whether a whole game's two files are there.
    async fn files_here(&self, id: &str, record: &Record) -> bool {
        let files = self.files_of(id, record);
        (match &files.launcher_path {
            Some(l) if !l.is_empty() => is_file(l).await,
            _ => true,
        }) && is_file(&files.sd_path).await
    }

    /// The catalog's save of the game, as a NAND title's `data` folder.
    fn save_dir(&self, id: &str) -> String {
        node_path::join(&[&self.folder(id), SAVE_FOLDER, "data"])
    }

    fn paths(&self, id: &str, launcher_name: Option<&str>) -> OwnFiles {
        let folder = self.folder(id);
        OwnFiles {
            launcher_path: launcher_name.filter(|n| !n.is_empty()).map(|n| node_path::join(&[&folder, "launcher", n])),
            sd_path: node_path::join(&[&folder, "sd.raw"]),
        }
    }

    /// The games whose files are whole on this computer (also ones the catalog no longer lists), the
    /// ones whose files are gone (`missing`), and the ones whose download did not finish (`partial`).
    pub async fn installed(&self) -> Vec<InstalledGame> {
        let Ok(mut ids) = dirs_in(&self.root()).await else {
            return Vec::new();
        };
        ids.sort_by(|a, b| js::compare(a, b));
        let mut games = Vec::new();
        for id in ids {
            let Some(record) = self.record(&id).await else { continue };
            let files = self.files_of(&id, &record);
            if record.complete() {
                let save_dir = if record.save().is_some_and(|s| !s.is_empty()) && is_directory(&self.save_dir(&id)).await { Some(self.save_dir(&id)) } else { None };
                let missing = (!self.files_here(&id, &record).await).then_some(true);
                games.push(InstalledGame {
                    name: catalog_game_name(&id, &record.name()),
                    release: record.release(),
                    launcher_path: files.launcher_path,
                    sd_path: files.sd_path,
                    card_root: record.card_root(),
                    card_codes: record.card_codes(),
                    own: record.own().map(|_| true),
                    save_dir,
                    missing,
                    partial: None,
                    id,
                });
            } else {
                games.push(InstalledGame {
                    name: catalog_game_name(&id, &record.name()),
                    release: record.release(),
                    launcher_path: files.launcher_path,
                    sd_path: files.sd_path,
                    card_root: None,
                    card_codes: None,
                    own: None,
                    save_dir: None,
                    missing: None,
                    partial: Some(true),
                    id,
                });
            }
        }
        games
    }

    /// `state({ refresh })`.
    pub async fn state(&self, refresh: bool) -> GamesResult<GamesState> {
        let catalog = self.read_catalog(refresh).await;
        let mut games = Vec::new();
        for game in catalog {
            let record = self.record(&game.id).await;
            let complete = record.as_ref().is_some_and(Record::complete);
            let missing = complete && !self.files_here(&game.id, record.as_ref().unwrap()).await;
            let status = if !complete || missing {
                EntryStatus::NotInstalled
            } else if record.as_ref().unwrap().release() == game.release {
                EntryStatus::Installed
            } else {
                EntryStatus::Update
            };
            let installed_release = (complete && !missing).then(|| record.as_ref().unwrap().release());
            games.push(GameEntry { game, status, installed_release, missing: missing.then_some(true) });
        }
        let covers_url = resolve_url("covers/", &self.opts().catalog_url).ok_or_else(|| GamesError::named("TypeError", "Invalid URL"))?;
        let st = self.st();
        // `[...new Set(this.queued)].filter((q) => q !== this.job?.id)`
        let mut kept: Vec<&Queued> = Vec::new();
        for q in &st.queued {
            if !kept.iter().any(|k| k.same(q, true)) {
                kept.push(q);
            }
        }
        // (An id that contains itself came at the payload's first level and is listed one level deeper,
        // in `queued`: its cycle's "ref" is moved by one.)
        let queued = kept.into_iter().filter(|q| !q.is_job(st.job.as_ref())).map(|q| ppo_common::js_payload::shift_refs(&q.id.to_wire(), 1)).collect();
        Ok(GamesState {
            catalog: if st.catalog_ok { CatalogStatus::Ready } else { CatalogStatus::Unreachable },
            covers_url,
            icons: st.icons.clone(),
            home: st.home.clone(),
            games,
            job: st.job.clone(),
            queued,
            error: st.error.clone(),
        })
    }

    async fn emit(&self, force: bool) {
        // Progress comes in many times a second: the page hears of it a few times a second.
        {
            let now = self.now();
            let mut st = self.st();
            if !force && now - st.last_emit < 200.0 {
                return;
            }
            st.last_emit = now;
        }
        if let Some(on_change) = self.opts().on_change {
            if let Ok(state) = self.state(false).await {
                on_change(state);
            }
        }
    }

    /// `void this.emit(force)`.
    fn emit_later(&self, force: bool) {
        let me = self.clone();
        tokio::spawn(async move { me.emit(force).await });
    }

    /// Stops the download running; its files stay for the next try to go on from.
    pub fn cancel(&self) {
        if let Some(abort) = &self.st().abort {
            abort.abort(Some(GamesError::cancelled()));
        }
    }

    /// Whether a download runs (for this game, or any).
    pub fn busy(&self, id: Option<&str>) -> bool {
        self.st().job.as_ref().is_some_and(|j| id.is_none_or(|id| j.id == id))
    }

    /// `await this.running`: every download asked for so far has ended.
    async fn wait_running(&self) {
        drop(self.0.running.lock().await);
    }

    /// Gets the game, or updates it to the catalog's release; resolves once its files are whole. One
    /// download runs at a time: a second call waits its turn. The catalog is read again first.
    pub async fn install(&self, id: &str) -> GamesResult<GamesState> {
        self.install_as(id, JsValue::String(id.to_owned())).await
    }

    /// `install(id)` with the id as the page sent it (`shown`): the queue keeps that value, and
    /// the state lists it; the download is of `id` (its text).
    pub async fn install_as(&self, id: &str, shown: JsValue) -> GamesResult<GamesState> {
        // Waiting its turn shows (Home's chip of it, the sidebar): a download that waited unseen behind
        // another game's looked stuck.
        let mine = {
            let mut st = self.st();
            let mine = Queued { id: shown, token: st.queued_made };
            st.queued_made += 1;
            st.queued.push(mine.clone());
            mine
        };
        // `void this.emit()` runs on until its first wait, and `this.running.then(go, go)` takes the
        // id out of the queue in a microtask after it. When the state is made without a file or the
        // network (a fresh catalog without games), it lists the id before `go` runs; otherwise `go`
        // runs first (when no download runs) and the state, made later, no longer lists it.
        let me = self.clone();
        let mut emit = Box::pin(async move { me.emit(true).await });
        if futures::poll!(emit.as_mut()).is_pending() {
            if let Ok(turn) = self.0.running.try_lock() {
                // `go` is a microtask: the turn is this call's from now on (`this.running` is its run),
                // but the calls made beside it (`Promise.all` of two installs) queue their ids first.
                tokio::task::yield_now().await;
                self.take_queued(&mine);
                tokio::spawn(emit);
                let result = self.do_install_in_turn(id).await;
                drop(turn);
                return result;
            }
            tokio::spawn(emit);
        }
        let Some(turn) = self.turn_unless_newest(id).await else {
            // Whole and the catalog's newest already (the download asked for first got it): nothing to wait for.
            self.take_queued(&mine);
            self.emit(true).await;
            return self.state(false).await;
        };
        self.take_queued(&mine);
        let result = self.do_install_in_turn(id).await;
        drop(turn);
        result
    }

    /// `do_install` with the turn held: tells the calls waiting theirs when it has ended.
    async fn do_install_in_turn(&self, id: &str) -> GamesResult<GamesState> {
        self.st().turn_of = Some(id.to_owned());
        let result = self.do_install(id).await;
        self.st().turn_of = None;
        self.0.installs_ended.send_modify(|n| *n += 1);
        result
    }

    /// The turn to download game `id`, or `None` once the game is whole at the catalog's newest release before then.
    /// Board card, 2026-12-18: Create room of Cobalt X while it updated asked for its download a second time; that call
    /// waited behind R+'s download, asked for after Cobalt's, so the room waited for R+ (Cobalt's chip showed the wait).
    async fn turn_unless_newest(&self, id: &str) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        let mut ended = self.0.installs_ended.subscribe();
        if self.is_newest_here(id).await {
            return None;
        }
        // (The lock's future keeps this call's place in the line while it waits.)
        let turn = self.0.running.lock();
        tokio::pin!(turn);
        loop {
            tokio::select! {
                biased;
                turn = &mut turn => return Some(turn),
                changed = ended.changed() => {
                    if changed.is_ok() && self.is_newest_here(id).await {
                        return None;
                    }
                }
            }
        }
    }

    /// Game `id` is on this computer, whole, at the catalog's release, and no install call of it has the turn.
    async fn is_newest_here(&self, id: &str) -> bool {
        if self.st().turn_of.as_deref() == Some(id) {
            return false;
        }
        let Some(game) = self.read_catalog(false).await.into_iter().find(|g| g.id == id) else {
            return false;
        };
        match self.record(id).await {
            Some(record) if record.complete() && record.release() == game.release => self.files_here(id, &record).await,
            _ => false,
        }
    }

    /// `this.queued.splice(this.queued.indexOf(id), 1)`: the first value `===` this call's id (an
    /// object only as itself; NaN never), else the last (`splice(-1, 1)`).
    fn take_queued(&self, mine: &Queued) {
        let mut st = self.st();
        match st.queued.iter().position(|q| q.same(mine, false)) {
            Some(at) => {
                st.queued.remove(at);
            }
            None => {
                st.queued.pop();
            }
        }
    }

    /// Gets an older release of the game beside it (`releases/<release>/`), for the replays played on it.
    ///
    /// `reason` is written into `installed.json` as it is given (the page sends "replay" or
    /// "download"); `None` (undefined) is "replay".
    pub async fn install_release(&self, id: &str, release: &str, reason: Option<serde_json::Value>) -> GamesResult<GamesState> {
        let _turn = self.0.running.lock().await;
        self.do_install_release(id, release, reason).await
    }

    /// The training pack build the catalog pins (`training`), from the catalog as last read (the
    /// kept copy when the site can't be reached). None when it pins none.
    pub async fn training(&self) -> Option<CatalogTraining> {
        self.read_catalog(false).await;
        self.st().training.clone()
    }

    /// Catalog game `id`'s newest release and the card roots of its older ones. None when the catalog
    /// could not be read just now or does not list the game.
    pub async fn newest_release(&self, id: &str) -> Option<CatalogNewest> {
        let catalog = self.read_catalog(false).await;
        if !self.st().catalog_ok {
            return None;
        }
        let game = catalog.into_iter().find(|g| g.id == id)?;
        let older_roots = game.releases.iter().flatten().filter_map(|r| r.card.root.clone().filter(|root| Some(root) != game.card.root.as_ref())).collect();
        Some(CatalogNewest { release: game.release, older_roots })
    }

    /// The older releases of a game (of every game without `id`) whose files are whole on this computer.
    ///
    /// A release folder whose `installed.json` is the JSON `null` fails the whole list with a
    /// TypeError (reading `complete` of null).
    pub async fn releases(&self, id: Option<&str>) -> GamesResult<Vec<KeptRelease>> {
        let ids = match id {
            Some(id) => vec![id.to_owned()],
            None => dirs_in(&self.root()).await.unwrap_or_default(),
        };
        let mut out = Vec::new();
        for game_id in ids {
            let dir = node_path::join(&[&self.folder(&game_id), RELEASES_FOLDER]);
            let mut names = dirs_in(&dir).await.unwrap_or_default();
            names.sort_by(|a, b| js::compare(a, b));
            for name in names {
                let folder = node_path::join(&[&dir, &name]);
                let record = match read_text(&node_path::join(&[&folder, INSTALLED_NAME])).await.and_then(|t| js_json::parse(&t).ok()) {
                    Some(JsValue::Object(record)) => Record(record),
                    Some(JsValue::Null) => return Err(GamesError::named("TypeError", "Cannot read properties of null (reading 'complete')")),
                    // (`record.complete` of a number, text or list is undefined: not whole)
                    _ => continue,
                };
                if !record.complete() || !matches!(record.0.get("release"), Some(JsValue::String(_))) {
                    continue;
                }
                let launcher_path = record.launcher_name().filter(|n| !n.is_empty()).map(|n| node_path::join(&[&folder, "launcher", &n]));
                let sd_path = node_path::join(&[&folder, "sd.raw"]);
                if !is_file(&sd_path).await {
                    continue;
                }
                if let Some(l) = &launcher_path {
                    if !is_file(l).await {
                        continue;
                    }
                }
                out.push(KeptRelease {
                    id: game_id.clone(),
                    release: record.release(),
                    launcher_path,
                    sd_path,
                    card_root: record.card_root(),
                    card_codes: record.card_codes(),
                    reason: record.0.get("reason").filter(|v| v.truthy()).map(JsValue::to_plain),
                    at: record.0.get("at").filter(|v| v.truthy()).map(JsValue::to_plain),
                });
            }
        }
        Ok(out)
    }

    /// The folders of a game's older releases (whole or not) by release.
    async fn release_folders(&self, id: &str) -> HashMap<String, String> {
        let dir = node_path::join(&[&self.folder(id), RELEASES_FOLDER]);
        let mut out = HashMap::new();
        for name in dirs_in(&dir).await.unwrap_or_default() {
            let folder = node_path::join(&[&dir, &name]);
            if let Some(JsValue::Object(record)) = read_text(&node_path::join(&[&folder, INSTALLED_NAME])).await.and_then(|t| js_json::parse(&t).ok()) {
                if let Some(release) = string_of(record.get("release")) {
                    out.insert(release, folder);
                }
            }
        }
        out
    }

    /// Deletes an older release kept for replays (a download of it running stops first).
    pub async fn remove_release(&self, id: &str, release: &str) -> GamesResult<()> {
        if !is_game_id(id) {
            return Err(GamesError::games("Not a game."));
        }
        let running_it = self.st().job.as_ref().is_some_and(|j| j.id == id && j.release.as_deref() == Some(release));
        if running_it {
            self.cancel();
            self.wait_running().await;
        }
        let Some(folder) = self.release_folders(id).await.remove(release) else {
            return Ok(());
        };
        rm_rf(&folder).await?;
        self.log(format!("{id} {release} (an older release, for replays): its files were deleted from this computer"));
        self.emit(true).await;
        Ok(())
    }

    /// The games on this computer (whole ones and downloads that did not finish) and what each takes on disk.
    pub async fn on_disk(&self) -> GamesResult<Vec<GameOnDisk>> {
        let mut out = Vec::new();
        for game in self.installed().await {
            if game.missing == Some(true) {
                continue;
            }
            let own = self.record(&game.id).await.and_then(|r| r.own());
            let own_bytes = match &own {
                Some(own) => size_of(&own.sd_path).await.unwrap_or(0) + match &own.launcher_path {
                    Some(l) if !l.is_empty() => size_of(l).await.unwrap_or(0),
                    _ => 0,
                },
                None => 0,
            };
            let folder_bytes = dir_bytes(&self.folder(&game.id)).await;
            let releases_bytes = dir_bytes(&node_path::join(&[&self.folder(&game.id), RELEASES_FOLDER])).await;
            let kept = self.releases(Some(&game.id)).await?;
            let folders = self.release_folders(&game.id).await;
            let mut releases = Vec::new();
            for r in kept {
                let bytes = match folders.get(&r.release) {
                    Some(f) => dir_bytes(f).await,
                    None => 0,
                };
                releases.push(ReleaseOnDisk { release: r.release, bytes, reason: r.reason, at: r.at });
            }
            out.push(GameOnDisk {
                id: game.id,
                name: game.name,
                release: game.release,
                bytes: (folder_bytes as i64 - releases_bytes as i64 + own_bytes as i64) as u64,
                own: game.own,
                partial: game.partial,
                releases,
            });
        }
        Ok(out)
    }

    fn start_job(&self, job: GameJob) -> Controller {
        let abort = Controller::new();
        let mut st = self.st();
        st.abort = Some(abort.clone());
        st.error = None;
        st.job = Some(job);
        abort
    }

    fn end_job(&self, error: Option<GamesStateError>, set_error: bool) {
        let mut st = self.st();
        if set_error {
            st.error = error;
        }
        st.job = None;
        st.abort = None;
    }

    async fn do_install_release(&self, id: &str, release: &str, reason: Option<serde_json::Value>) -> GamesResult<GamesState> {
        let catalog = self.read_catalog(true).await;
        let Some(game) = catalog.into_iter().find(|g| g.id == id) else {
            return Err(GamesError::games("This game is not in the list of games any more."));
        };
        if game.release == release {
            return self.do_install(id).await;
        }
        let Some(old) = game.releases.iter().flatten().find(|r| r.release == release).cloned() else {
            return Err(GamesError::games(format!("{} {release} is not in the list of games.", game.name)));
        };
        if self.releases(Some(id)).await?.iter().any(|r| r.release == release) {
            return self.state(false).await;
        }
        let abort = self.start_job(GameJob { id: id.into(), release: Some(release.into()), phase: JobPhase::Check, done: 0.0, total: old.card.bytes as f64, progress_first: false });
        let signal = abort.signal();
        self.emit(true).await;
        let started = self.now();
        let result: GamesResult<()> = async {
            let folder = node_path::join(&[&self.folder(id), RELEASES_FOLDER, &release_folder(release)]);
            let launcher_name = old.launcher.as_ref().map(|l| l.name.clone());
            let launcher_path = launcher_name.as_ref().map(|n| node_path::join(&[&folder, "launcher", n]));
            let sd_path = node_path::join(&[&folder, "sd.raw"]);
            mkdir_p(&node_path::dirname(launcher_path.as_deref().unwrap_or(&sd_path))).await?;
            let mut next = new_record(id, &game.name, release, launcher_name.as_deref(), old.card.root.as_deref(), old.card_codes.as_ref());
            next.set("reason", reason.as_ref().map_or_else(|| JsValue::String("replay".into()), JsValue::from_wire));
            next.set("at", JsValue::String(js_json::date_to_iso_string(self.now()).unwrap_or_default()));
            next.set("complete", JsValue::Bool(false));
            let installed_json = node_path::join(&[&folder, INSTALLED_NAME]);
            write_file(&installed_json, Record(next.clone()).to_json()).await?;
            // The card is written over now: what the launcher wrote into the one here (ppo_dolphin_install::sd_card_in_place) goes.
            forget_card_in_place(&sd_path).await?;
            let fetch_range = self.fetch_range();
            let card_files = StoreFileSha { url: old.card.files.url.clone(), bytes: old.card.files.bytes, sha256: old.card.files.sha256.clone() };
            let list = self.fetch_list(old.card.bytes, Some(&card_files), &fetch_range, &signal).await?;
            let record = self.record(id).await;
            let current = record.as_ref().filter(|r| r.complete()).map(|r| self.files_of(id, r).sd_path);
            let local = self.local_cards(id, current.into_iter().collect()).await?;
            let launcher = old.launcher.as_ref().map(|l| LauncherFile { bytes: l.bytes, sha256: l.sha256.clone(), url: Some(l.url.clone()) });
            let fetched = self
                .from_list(
                    ListGame { id, name: &game.name, release, launcher, card_bytes: old.card.bytes },
                    list.as_ref().expect("a list"),
                    &AssembleSource::Packs(old.card.packs.clone()),
                    Paths { launcher_path: launcher_path.as_deref(), sd_path: &sd_path, local: &local, fetch_range: &fetch_range, signal: &signal },
                )
                .await?;
            forget_card_in_place(&sd_path).await?;
            next.set("complete", JsValue::Bool(true));
            write_file(&installed_json, Record(next).to_json()).await?;
            self.log(format!(
                "{} {release} (an older release, for replays) is here: {fetched} bytes downloaded, {} s",
                game.name,
                js::number_to_string(js::math_round((self.now() - started) / 1000.0))
            ));
            Ok(())
        }
        .await;
        if let Err(err) = result {
            let cancelled = signal.aborted();
            self.end_job((!cancelled).then(|| GamesStateError { id: id.into(), message: err.message.clone() }), true);
            self.log(format!("{} {release}: the download {}", game.name, if cancelled { "was cancelled".to_owned() } else { format!("failed: {err}") }));
            self.emit(true).await;
            return Err(if cancelled { GamesError::cancelled() } else { err });
        }
        self.end_job(None, false);
        self.emit(true).await;
        self.state(false).await
    }

    async fn do_install(&self, id: &str) -> GamesResult<GamesState> {
        let catalog = self.read_catalog(true).await;
        let Some(game) = catalog.into_iter().find(|g| g.id == id) else {
            return Err(GamesError::games("This game is not in the list of games any more."));
        };
        let record = self.record(id).await;
        let here = match &record {
            Some(r) if r.complete() => self.files_here(id, r).await,
            _ => false,
        };
        if here && record.as_ref().unwrap().release() == game.release {
            // Installed by a launcher from before saves (or before the catalog had this one).
            if self.fetch_save(&game, None).await? {
                let list = self.installed().await;
                self.on_installed(list, None).await?;
            }
            return self.state(false).await;
        }
        // The player's own copy of this very release: the game, where it is.
        if !here && self.adopt(&game).await? {
            return self.state(false).await;
        }
        let abort = self.start_job(GameJob { id: id.into(), release: None, phase: JobPhase::Check, done: 0.0, total: game.card.bytes as f64, progress_first: false });
        let signal = abort.signal();
        self.emit(true).await;
        let started = self.now();
        let result = self.install_files(&game, record.as_ref(), &signal, started).await;
        if let Err(err) = result {
            let cancelled = signal.aborted();
            self.end_job((!cancelled).then(|| GamesStateError { id: id.into(), message: err.message.clone() }), true);
            self.log(format!("{} {}: the download {}", game.name, game.release, if cancelled { "was cancelled".to_owned() } else { format!("failed: {err}") }));
            self.emit(true).await;
            // Its files are no game to play now (an update that stopped has written over part of the older release).
            let list = self.installed().await;
            self.on_installed(list, None).await?;
            self.emit(true).await;
            return Err(if cancelled { GamesError::cancelled() } else { err });
        }
        self.end_job(None, false);
        // Done shows at once: the games manager's hashing of the new card takes seconds (on a hard disk
        // more), and the page held the last progress (99%) all that time.
        self.emit(true).await;
        let list = self.installed().await;
        self.on_installed(list, None).await?;
        self.emit(true).await;
        self.state(false).await
    }

    /// doInstall's `try` block.
    async fn install_files(&self, game: &CatalogGame, record: Option<&Record>, signal: &Signal, started: f64) -> GamesResult<()> {
        let id = game.id.as_str();
        let folder = self.folder(id);
        let launcher_name = game.launcher.as_ref().map(|l| l.name.clone());
        let OwnFiles { launcher_path, sd_path } = self.paths(id, launcher_name.as_deref());
        mkdir_p(&node_path::dirname(launcher_path.as_deref().unwrap_or(&sd_path))).await?;
        let mut next = new_record(id, &game.name, &game.release, launcher_name.as_deref(), game.card.root.as_deref(), game.card_codes.as_ref());
        next.set("complete", JsValue::Bool(false));
        let installed_json = node_path::join(&[&folder, INSTALLED_NAME]);
        write_file(&installed_json, Record(next.clone()).to_json()).await?;
        // The card is written over now: what the launcher wrote into the one here (ppo_dolphin_install::sd_card_in_place) goes.
        forget_card_in_place(&sd_path).await?;
        // An older release's launcher file under another name goes.
        if let Some(old_name) = record.and_then(Record::launcher_name).filter(|n| !n.is_empty()) {
            if Some(&old_name) != launcher_name.as_ref() {
                rm_file(&node_path::join(&[&folder, "launcher", &old_name])).await?;
            }
        }
        let fetch_range = self.fetch_range();
        // The card as its files, when the catalog has it: the files that changed are fetched wherever
        // they are on the card (card_files.rs); a list that can't be read leaves the card's chunks
        // (card.index) to do it.
        let list = match self.fetch_list(game.card.bytes, game.card.files.as_ref(), &fetch_range, signal).await {
            Ok(list) => list,
            Err(err) => {
                if signal.aborted() {
                    return Err(err);
                }
                self.log(format!("{} {}: its list of files could not be read ({err}); using its chunks", game.name, game.release));
                None
            }
        };
        let index_cell: tokio::sync::OnceCell<PackIndex> = tokio::sync::OnceCell::new();
        let get_index = || async {
            index_cell
                .get_or_try_init(|| async {
                    let index_file = fetch_range(game.card.index.url.clone(), 0, game.card.index.bytes as i64 - 1, Some(signal.clone())).await?;
                    if sha256_hex(&index_file) != game.card.index.sha256 {
                        return Err(GamesError::games("The game's file list is not what the list of games says."));
                    }
                    let index = parse_index(&index_file)?;
                    if index.card_bytes != game.card.bytes {
                        return Err(GamesError::games("The game's file list is not what the list of games says."));
                    }
                    Ok(index)
                })
                .await
                .cloned()
        };
        // The cards here a list's pieces are copied from: the release before (the player's own copy, if
        // it was theirs), the player's own copies they added, and the game's older releases kept for
        // replays. Our store's chunks come from the same cards, at the same place on them.
        let theirs = match self.opts().player_cards {
            Some(f) => f(game.clone()).await.unwrap_or_default(),
            None => Vec::new(),
        };
        let mut own_cards: Vec<String> = record.and_then(Record::own).map(|o| o.sd_path).filter(|s| !s.is_empty()).into_iter().collect();
        own_cards.extend(theirs);
        let first = if list.is_some() { std::iter::once(sd_path.clone()).chain(own_cards.iter().cloned()).collect() } else { own_cards.clone() };
        let local = self.local_cards(id, first).await?;
        let chunk_local: Vec<String> = if list.is_some() { Vec::new() } else { local.iter().filter(|c| resolve(c) != resolve(&sd_path)).cloned().collect() };
        if list.is_none() {
            // An older release that was the player's own copy: its card is where this one starts from.
            self.seed_from_own(game, record, &sd_path).await?;
        }
        // A card here already (an older release, or a download that stopped) or cards to copy from: our
        // store first, which fetches only the chunks that differ, where a makers' download is the whole
        // card again. Else its makers' downloads first, our store last. A failure goes on to the next
        // one; only the last one's reaches the player.
        let store_has = game.launcher.as_ref().is_none_or(|l| l.url.is_some()) && (!game.card.parts.is_empty() || (list.is_some() && game.card.packs.as_ref().is_some_and(|p| !p.is_empty())));
        let store: Vec<Route> = if store_has { vec![Route::Store] } else { Vec::new() };
        let sources: Vec<Route> = game.sources.iter().flatten().cloned().map(Route::Source).collect();
        // A makers' card file is fetched chunk by chunk as our pack is, so it goes first either way.
        let routes: Vec<Route> = if is_file(&sd_path).await || !local.is_empty() {
            let cards = sources.iter().filter(|r| matches!(r, Route::Source(s) if s.is_card())).cloned();
            let zips = sources.iter().filter(|r| matches!(r, Route::Source(s) if !s.is_card())).cloned();
            cards.chain(store.iter().cloned()).chain(zips).collect()
        } else {
            sources.iter().cloned().chain(store.iter().cloned()).collect()
        };
        let same_release = record.map(Record::release).as_deref() == Some(game.release.as_str());
        let launcher = game.launcher.as_ref().map(|l| LauncherFile { bytes: l.bytes, sha256: l.sha256.clone(), url: l.url.clone() });
        for (i, route) in routes.iter().enumerate() {
            let attempt: GamesResult<u64> = async {
                let list_from: Option<AssembleSource> = match (&list, route) {
                    (None, _) => None,
                    (Some(_), Route::Store) => game.card.packs.as_ref().filter(|p| !p.is_empty()).map(|p| AssembleSource::Packs(p.clone())),
                    (Some(_), Route::Source(CatalogSource::Card { url, .. })) => Some(AssembleSource::Plain(url.clone())),
                    (Some(_), Route::Source(_)) => None,
                };
                let paths = Paths { launcher_path: launcher_path.as_deref(), sd_path: &sd_path, local: &local, fetch_range: &fetch_range, signal };
                if let (Some(list), Some(from)) = (&list, &list_from) {
                    return self.from_list(ListGame { id, name: &game.name, release: &game.release, launcher: launcher.clone(), card_bytes: game.card.bytes }, list, from, paths).await;
                }
                let chunk_paths = Paths { local: &chunk_local, ..paths };
                match route {
                    Route::Store => self.from_store(game, &get_index().await?, &game.card.parts, chunk_paths).await,
                    Route::Source(source @ CatalogSource::Card { .. }) => {
                        let parts = [StoreFile { url: source.url().to_owned(), bytes: source.bytes() }];
                        self.from_store(game, &plain_card_index(&get_index().await?), &parts, chunk_paths).await
                    }
                    Route::Source(source) => self.from_source(game, source, &get_index().await?, launcher_path.as_deref(), &sd_path, same_release, signal).await,
                }
            }
            .await;
            match attempt {
                Ok(fetched) => {
                    let how = match record.filter(|r| r.complete()) {
                        Some(r) => format!("updated from {}", r.release()),
                        None => "installed".to_owned(),
                    };
                    self.log(format!(
                        "{} {} is {how} from {}: {fetched} bytes downloaded, {} s",
                        game.name,
                        game.release,
                        describe_route(route),
                        js::number_to_string(js::math_round((self.now() - started) / 1000.0))
                    ));
                    break;
                }
                Err(err) => {
                    if signal.aborted() || i == routes.len() - 1 {
                        return Err(err);
                    }
                    self.log(format!("{} {}: the download from {} failed ({err}); trying {}", game.name, game.release, describe_route(route), describe_route(&routes[i + 1])));
                }
            }
        }
        // What a makers' download left beside the card when our store finished it instead.
        let mut leftovers = vec![format!("{sd_path}.packed"), format!("{sd_path}.part"), format!("{sd_path}.next")];
        if let Some(l) = &launcher_path {
            leftovers.push(format!("{l}.part"));
        }
        for leftover in leftovers {
            rm_file(&leftover).await?;
        }
        forget_card_in_place(&sd_path).await?;
        next.set("complete", JsValue::Bool(true));
        write_file(&installed_json, Record(next).to_json()).await?;
        self.fetch_save(game, Some(signal)).await?;
        Ok(())
    }

    fn set_job(&self, id: &str, phase: JobPhase, done: f64, total: f64) {
        {
            let mut st = self.st();
            // (an older release's download stays that release's)
            let release = st.job.as_ref().filter(|j| j.id == id).and_then(|j| j.release.clone());
            st.job = Some(GameJob { id: id.into(), release, phase, done, total, progress_first: true });
        }
        // A phase's last step always shows (the throttle dropped it, so the page stayed at 99% while
        // the card was written out).
        self.emit_later(total > 0.0 && done >= total);
    }

    fn progress_to_job(&self, id: &str, p: PackProgress) {
        let phase = match p.phase {
            ProgressPhase::Check => JobPhase::Check,
            ProgressPhase::Download => JobPhase::Download,
        };
        self.set_job(id, phase, p.done, p.total);
    }

    /// The player's own copy of the game's release, used as the game where its files are. True when it was taken.
    async fn adopt(&self, game: &CatalogGame) -> GamesResult<bool> {
        let copy = match self.opts().own_copy {
            Some(f) => f(game.clone()).await.ok().flatten(),
            None => None,
        };
        let Some(copy) = copy else {
            return Ok(false);
        };
        let card_bytes = size_of(&copy.sd_path).await.map_or(-1, |s| s as i64);
        let launcher_same = match &game.launcher {
            Some(l) => match copy.launcher_path.as_deref().filter(|p| !p.is_empty()) {
                Some(p) => sha256_file(p).await.as_deref() == Some(l.sha256.as_str()),
                None => false,
            },
            None => copy.launcher_path.as_deref().is_none_or(str::is_empty),
        };
        if card_bytes != game.card.bytes as i64 || !launcher_same {
            return Ok(false);
        }
        let launcher_name = copy.launcher_path.as_deref().filter(|p| !p.is_empty()).map(node_path::basename);
        let mut record = new_record(&game.id, &game.name, &game.release, launcher_name.as_deref(), game.card.root.as_deref(), game.card_codes.as_ref());
        record.set("complete", JsValue::Bool(true));
        let mut own = JsObject::new();
        own.set("launcherPath", copy.launcher_path.clone().map_or(JsValue::Null, JsValue::String));
        own.set("sdPath", JsValue::String(copy.sd_path.clone()));
        record.set("own", JsValue::Object(own));
        mkdir_p(&self.folder(&game.id)).await?;
        write_file(&node_path::join(&[&self.folder(&game.id), INSTALLED_NAME]), Record(record).to_json()).await?;
        self.fetch_save(game, None).await?;
        self.st().error = None;
        self.log(format!("{} {} is the player's own copy at {}: used where it is", game.name, game.release, copy.sd_path));
        let list = self.installed().await;
        self.on_installed(list, None).await?;
        self.emit(true).await;
        Ok(true)
    }

    /// The games the player added that are a catalog game file for file, taken as those games. Runs between downloads.
    pub async fn adopt_own_copies(&self) -> GamesResult<()> {
        let _turn = self.0.running.lock().await;
        for game in self.read_catalog(false).await {
            let record = self.record(&game.id).await;
            let whole = match &record {
                Some(r) if r.complete() => self.files_here(&game.id, r).await,
                _ => false,
            };
            if !whole {
                self.adopt(&game).await?;
            }
        }
        Ok(())
    }

    /// The catalog's saves of the games on this computer that do not have theirs. Runs between downloads.
    pub async fn fetch_saves(&self) -> GamesResult<()> {
        let _turn = self.0.running.lock().await;
        let mut fetched = false;
        for game in self.read_catalog(false).await {
            fetched = self.fetch_save(&game, None).await? || fetched;
        }
        if fetched {
            let list = self.installed().await;
            self.on_installed(list, None).await?;
        }
        Ok(())
    }

    /// The catalog's save of an installed game into `save/data/`, unless the one there is it; true
    /// when it was fetched. One that can't be had is logged and left out. Only a cancel throws.
    async fn fetch_save(&self, game: &CatalogGame, signal: Option<&Signal>) -> GamesResult<bool> {
        let Some(save) = &game.save else {
            return Ok(false);
        };
        let Some(record) = self.record(&game.id).await.filter(Record::complete) else {
            return Ok(false);
        };
        let dir = self.save_dir(&game.id);
        if record.save().as_deref() == Some(save.sha256.as_str()) && is_directory(&dir).await {
            return Ok(false);
        }
        let staging = format!("{dir}.part");
        let result: GamesResult<()> = async {
            let packed = self.fetch_range()(save.url.clone(), 0, save.bytes as i64 - 1, signal.cloned()).await?;
            if sha256_hex(&packed) != save.sha256 {
                return Err(GamesError::games("the save is not what the list of games says"));
            }
            let total: u64 = save.files.iter().map(|f| f.bytes).sum();
            let raw = crate::pack::inflate_raw_sync(&packed, total.max(1) as usize).ok_or_else(|| GamesError::error("unexpected end of file"))?;
            if raw.len() as u64 != total {
                return Err(GamesError::games("the save is not what the list of games says"));
            }
            rm_rf(&staging).await?;
            mkdir_p(&staging).await?;
            let mut at = 0usize;
            for file in &save.files {
                write_file(&node_path::join(&[&staging, &file.name]), &raw[at..at + file.bytes as usize]).await?;
                at += file.bytes as usize;
            }
            rm_rf(&dir).await?;
            ppo_common::node_fs::rename(&staging, &dir).await.map_err(GamesError::from)?;
            let mut with_save = record.0.clone();
            with_save.set("save", JsValue::String(save.sha256.clone()));
            write_file(&node_path::join(&[&self.folder(&game.id), INSTALLED_NAME]), Record(with_save).to_json()).await?;
            self.log(format!("{} {}: its save ({} files) is in {dir}", game.name, game.release, save.files.len()));
            Ok(())
        }
        .await;
        match result {
            Ok(()) => Ok(true),
            Err(err) => {
                let _ = rm_rf(&staging).await;
                if signal.is_some_and(Signal::aborted) {
                    return Err(err);
                }
                self.log(format!("{} {}: its save could not be downloaded ({err})", game.name, game.release));
                Ok(false)
            }
        }
    }

    /// An update of a game that was the player's own copy: their card copied in as the one the new
    /// release's download starts from (only its chunks that differ are fetched).
    async fn seed_from_own(&self, game: &CatalogGame, record: Option<&Record>, sd_path: &str) -> GamesResult<()> {
        let Some(own) = record.and_then(Record::own).map(|o| o.sd_path).filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        if is_file(sd_path).await || !is_file(&own).await {
            return Ok(());
        }
        let bytes = size_of(&own).await.unwrap_or(0);
        self.ensure_space(&node_path::dirname(sd_path), bytes.max(game.card.bytes) as f64, game).await?;
        let part = format!("{sd_path}.part");
        let copy = async {
            ppo_common::node_fs::copy_file(&own, &part, 0).await.map_err(GamesError::from)?;
            ppo_common::node_fs::rename(&part, sd_path).await.map_err(GamesError::from)?;
            Ok::<(), GamesError>(())
        };
        match copy.await {
            Ok(()) => self.log(format!("{}: the update starts from the player's own copy at {own}", game.name)),
            Err(err) => {
                rm_file(&part).await?;
                self.log(format!("{}: the player's own copy at {own} could not be copied ({err})", game.name));
            }
        }
        Ok(())
    }

    /// Writes the launcher file from our store when the one here is not it. Resolves with its bytes.
    async fn fetch_launcher(&self, launcher: &LauncherFile, launcher_path: &str, fetch_range: &RangeFetch, signal: &Signal, need_url: bool) -> GamesResult<u64> {
        if sha256_file(launcher_path).await.as_deref() == Some(launcher.sha256.as_str()) {
            return Ok(0);
        }
        let url = match &launcher.url {
            Some(url) => url.clone(),
            None if need_url => return Err(GamesError::games("The game's launcher file is not in the list of games.")),
            // (`game.launcher.url!`: never without one on this route)
            None => String::from("undefined"),
        };
        let data = fetch_range(url, 0, launcher.bytes as i64 - 1, Some(signal.clone())).await?;
        if sha256_hex(&data) != launcher.sha256 {
            return Err(GamesError::games("The game's launcher file is not what the list of games says."));
        }
        write_file(launcher_path, &data).await?;
        Ok(data.len() as u64)
    }

    /// The game's files from our store: the launcher file, then the card made from the pack. Resolves with the bytes downloaded.
    async fn from_store(&self, game: &CatalogGame, index: &PackIndex, parts: &[StoreFile], opts: Paths<'_>) -> GamesResult<u64> {
        let Paths { launcher_path, sd_path, local, fetch_range, signal } = opts;
        // Room for the card before its first byte: its whole size for a first install, nothing more for an update.
        let have = size_of(sd_path).await.unwrap_or(0);
        self.ensure_space(&node_path::dirname(sd_path), (game.card.bytes as f64 - have as f64).max(0.0), game).await?;
        let mut fetched = 0;
        // A card-only game has no launcher file (docs/design/sd-only-mods.md).
        if let (Some(l), Some(path)) = (&game.launcher, launcher_path) {
            let launcher = LauncherFile { bytes: l.bytes, sha256: l.sha256.clone(), url: l.url.clone() };
            fetched += self.fetch_launcher(&launcher, path, fetch_range, signal, false).await?;
        }
        let me = self.clone();
        let id = game.id.clone();
        let on = move |p: PackProgress| me.progress_to_job(&id, p);
        let result = assemble_card(AssembleCard { file: sd_path, index, parts, fetch_range, signal: Some(signal), on_progress: Some(&on), local }).await?;
        if result.copied_chunks > 0 {
            self.log(format!("{} {}: {} chunks copied from the cards here", game.name, game.release, result.copied_chunks));
        }
        Ok(fetched + result.fetched_bytes)
    }

    /// A card's list of files (`card.files`), checked against the catalog; None when the catalog has none.
    async fn fetch_list(&self, card_bytes: u64, files: Option<&StoreFileSha>, fetch_range: &RangeFetch, signal: &Signal) -> GamesResult<Option<CardFiles>> {
        let Some(files) = files else {
            return Ok(None);
        };
        let file = fetch_range(files.url.clone(), 0, files.bytes as i64 - 1, Some(signal.clone())).await?;
        if sha256_hex(&file) != files.sha256 {
            return Err(GamesError::games("The game's list of files is not what the list of games says."));
        }
        let list = crate::file::blocking(move || parse_card_files(&file)).await?;
        if list.card_bytes != card_bytes {
            return Err(GamesError::games("The game's list of files is not what the list of games says."));
        }
        Ok(Some(list))
    }

    /// The cards on this computer a game's download can copy pieces from: `first` (where they are
    /// files), then the game's older releases kept for replays.
    async fn local_cards(&self, id: &str, first: Vec<String>) -> GamesResult<Vec<String>> {
        let mut cards: Vec<String> = Vec::new();
        let kept = self.releases(Some(id)).await?.into_iter().map(|r| r.sd_path);
        for card in first.into_iter().chain(kept) {
            if is_file(&card).await && !cards.iter().any(|c| resolve(c) == resolve(&card)) {
                cards.push(card);
            }
        }
        Ok(cards)
    }

    /// The game's files from its list of files: the launcher file (our store's), then the card made
    /// beside the one here (`<sd>.next`, so the release before stays whole until the new one is) and
    /// put in its place. Resolves with the bytes downloaded.
    async fn from_list(&self, game: ListGame<'_>, list: &CardFiles, from: &AssembleSource, opts: Paths<'_>) -> GamesResult<u64> {
        let Paths { launcher_path, sd_path, local, fetch_range, signal } = opts;
        let next = format!("{sd_path}.next");
        let have = size_of(&next).await.unwrap_or(0);
        self.ensure_space_named(&node_path::dirname(sd_path), (game.card_bytes as f64 - have as f64).max(0.0), game.name).await?;
        let mut fetched = 0;
        if let (Some(l), Some(path)) = (&game.launcher, launcher_path) {
            fetched += self.fetch_launcher(l, path, fetch_range, signal, true).await?;
        }
        // The card here already the new release's (an install that stopped after its card was whole) is the start.
        let sources: Vec<String> = local.iter().filter(|c| resolve(c) != resolve(&next)).cloned().collect();
        let me = self.clone();
        let id = game.id.to_owned();
        let on = move |p: PackProgress| me.progress_to_job(&id, p);
        let result = assemble_from_files(AssembleFromFiles { file: &next, list, local: &sources, from: Some(from), fetch_range, signal: Some(signal), on_progress: Some(&on) }).await?;
        if let Err(err) = ppo_common::node_fs::rename(&next, sd_path).await {
            return Err(GamesError::games(format!("{}'s SD card could not be replaced ({}). Close the game if it is open, then try again.", game.name, err.message)));
        }
        self.log(format!(
            "{} {}: card made from its list of files: {} bytes copied from the cards here, {} kept, {} downloaded (check and copy {} s, download {} s)",
            game.name,
            game.release,
            result.copied_bytes,
            result.kept_bytes,
            result.fetched_bytes,
            js::number_to_string(js::math_round(result.check_ms / 1000.0)),
            js::number_to_string(js::math_round(result.download_ms / 1000.0))
        ));
        Ok(fetched + result.fetched_bytes)
    }

    /// The game's files from one of its makers' downloads: the two entries out of their archive by
    /// Range requests, the card checked against our index chunk by chunk. Resolves with the bytes downloaded.
    #[allow(clippy::too_many_arguments)]
    async fn from_source(&self, game: &CatalogGame, source: &CatalogSource, index: &PackIndex, launcher_path: Option<&str>, sd_path: &str, same_release: bool, signal: &Signal) -> GamesResult<u64> {
        let CatalogSource::Zip { url, bytes, launcher_entry, card_entry, .. } = source else {
            return Err(GamesError::games("This game has no download of its makers."));
        };
        // Makers' downloads are of games with a launcher (a card-only game's card is ours).
        let (Some(launcher), Some(launcher_path)) = (&game.launcher, launcher_path) else {
            return Err(GamesError::games("This game has no download of its makers."));
        };
        let where_ = host(url);
        let packed_file = format!("{sd_path}.packed");
        let fetch = self.opts().fetch;
        let fetch_ref: Option<&dyn Fetch> = fetch.as_deref();
        let mut fetched: u64 = 0;
        // The card of an install of this release that stopped after the card was whole.
        let card_ready = same_release && size_of(sd_path).await == Some(game.card.bytes) && self.card_matches(game, index, sd_path, signal).await?;
        let mut attempt = 1;
        loop {
            let before = size_of(&packed_file).await.unwrap_or(0);
            let result: GamesResult<bool> = async {
                let zip = open_remote_zip(url, OpenRemoteZip { fetch: fetch_ref, signal: Some(signal.base()) }).await?;
                if zip.size != *bytes {
                    return Err(GamesError::games(format!("The download at {where_} has changed since the list of games was written.")));
                }
                let l_entry = zip.entries.iter().find(|e| &e.name == launcher_entry);
                let c_entry = zip.entries.iter().find(|e| &e.name == card_entry);
                let (Some(l_entry), Some(c_entry)) = (l_entry, c_entry) else {
                    return Err(GamesError::games(format!("The download at {where_} is not the one the list of games names.")));
                };
                if l_entry.size != launcher.bytes || c_entry.size != game.card.bytes || !readable_method(l_entry.method) || !readable_method(c_entry.method) {
                    return Err(GamesError::games(format!("The download at {where_} is not the one the list of games names.")));
                }
                if sha256_file(launcher_path).await.as_deref() != Some(launcher.sha256.as_str()) {
                    let items = [ExtractItem { entry: l_entry.clone(), file: launcher_path.to_owned() }];
                    extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch: fetch_ref, signal: Some(signal.base()), on_progress: None }).await?;
                    fetched += l_entry.compressed_size;
                    if sha256_file(launcher_path).await.as_deref() != Some(launcher.sha256.as_str()) {
                        rm_file(launcher_path).await?;
                        return Err(GamesError::games("The game's launcher file is not what the list of games says."));
                    }
                }
                if card_ready {
                    return Ok(true);
                }
                // The packed card and the card it unpacks to are both on the disk for a while.
                self.ensure_space(&node_path::dirname(sd_path), (c_entry.compressed_size as f64 - before as f64).max(0.0) + game.card.bytes as f64, game).await?;
                let me = self.clone();
                let id = game.id.clone();
                let mut on = move |phase: LargePhase, done: u64, total: u64| {
                    let phase = match phase {
                        LargePhase::Download => JobPhase::Download,
                        LargePhase::Unpack => JobPhase::Unpack,
                    };
                    me.set_job(&id, phase, done as f64, total as f64);
                };
                extract_large_entry(&zip, c_entry, sd_path, &packed_file, ExtractLargeEntry { fetch: fetch_ref, signal: Some(signal.base()), on_progress: Some(&mut on), verify_crc: false }).await?;
                fetched += c_entry.compressed_size - before;
                Ok(false)
            }
            .await;
            match result {
                Ok(true) => return Ok(fetched),
                Ok(false) => break,
                Err(err) => {
                    // A download that stopped on the way is opened again (a release asset's signed
                    // address does not last long) and goes on, as long as each try gets further.
                    let after = size_of(&packed_file).await.unwrap_or(0);
                    if signal.aborted() || err.is_games_error() || attempt >= SOURCE_TRIES || after <= before {
                        return Err(err);
                    }
                    fetched += after - before;
                    self.log(format!("{}: the download from {where_} stopped ({err}); going on", game.name));
                }
            }
            attempt += 1;
        }
        if !self.card_matches(game, index, sd_path, signal).await? {
            return Err(GamesError::games(format!("The download at {where_} is not the one the list of games names.")));
        }
        Ok(fetched)
    }

    /// Whether the card at `sd_path` is the index's, chunk by chunk (nothing is fetched; it is only read).
    async fn card_matches(&self, game: &CatalogGame, index: &PackIndex, sd_path: &str, signal: &Signal) -> GamesResult<bool> {
        let nothing: RangeFetch = Arc::new(|_, _, _, _| Box::pin(async { Err(GamesError::games("Nothing is fetched here.")) }));
        let me = self.clone();
        let id = game.id.clone();
        let on = move |p: PackProgress| {
            if p.phase == ProgressPhase::Check {
                me.progress_to_job(&id, p);
            }
        };
        match assemble_card(AssembleCard { file: sd_path, index, parts: &[], fetch_range: &nothing, signal: Some(signal), on_progress: Some(&on), local: &[] }).await {
            Ok(result) => Ok(result.written_chunks == 0),
            Err(err) => {
                if signal.aborted() {
                    return Err(err);
                }
                Ok(false)
            }
        }
    }

    /// Room for `need_bytes` more (and some to spare) on the disk `folder` is on.
    async fn ensure_space(&self, folder: &str, need_bytes: f64, game: &CatalogGame) -> GamesResult<()> {
        self.ensure_space_named(folder, need_bytes, &game.name).await
    }

    async fn ensure_space_named(&self, folder: &str, need_bytes: f64, name: &str) -> GamesResult<()> {
        let need = need_bytes + 64.0 * 1024.0 * 1024.0;
        let free = match self.opts().free_bytes {
            Some(f) => f(folder.to_owned()).await,
            None => None,
        };
        if let Some(free) = free {
            if free < need {
                let gb = |n: f64| js::to_fixed(n / 1024f64.powi(3), 1);
                return Err(GamesError::games(format!("Not enough disk space for {name}: it needs {} GB, {} GB are free.", gb(need), gb(free))));
            }
        }
        Ok(())
    }

    /// Deletes the game's files. Its room saves are the games manager's, by its hash: they stay.
    pub async fn remove(&self, id: &str) -> GamesResult<()> {
        if self.busy(Some(id)) {
            self.cancel();
            self.wait_running().await;
        }
        if !is_game_id(id) {
            return Err(GamesError::games("Not a game."));
        }
        // A game that was the player's own copy (`own`, before one card per game) leaves their files as
        // they are: only the launcher's own are deleted.
        rm_rf(&self.folder(id)).await?;
        self.log(format!("{id}: its files were deleted from this computer"));
        let list = self.installed().await;
        self.on_installed(list, Some(id.to_owned())).await?;
        self.emit(true).await;
        Ok(())
    }
}

/// Node's fetch with `cache: "no-store"`, for the catalog: undici adds `pragma: no-cache` and
/// `cache-control: no-cache` itself, after `user-agent` (where a caller's headers would go first). The two
/// headers the catalog's request carries for stand-ins are the mode here, not headers of the caller.
struct NoStoreFetch;

impl Fetch for NoStoreFetch {
    fn fetch<'a>(&'a self, request: Request<'a>) -> ppo_dolphin_install::BoxFuture<'a, ppo_dolphin_install::error::InstallResult<ppo_dolphin_install::fetch::Response>> {
        use ppo_common::node_fetch::{Cache, HeadersInit, NodeFetch, RequestInit};
        Box::pin(async move {
            let headers = request
                .headers
                .iter()
                .filter(|(name, _)| !name.eq_ignore_ascii_case("pragma") && !name.eq_ignore_ascii_case("cache-control"))
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect();
            let init = RequestInit { headers: HeadersInit::List(headers), cache: Cache::NoStore, ..RequestInit::default() };
            let answer = NodeFetch.request(request.url, init).await?;
            Ok(ppo_dolphin_install::fetch::Response { status: answer.status, status_text: answer.status_text, url: answer.url, headers: answer.headers, body: answer.body })
        })
    }
}
