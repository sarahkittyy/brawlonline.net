//! The GameAssetsManager: when the asset cache is made again, and what the page is told.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_brawl_assets::node_path;
use ppo_core::Scope;
use ppo_ipc::{IpcError, IpcResult};
use serde_json::{Map, Value};

use crate::js;
use crate::types::{GameAssetManifest, GameAssetsProgress, GameAssetsState, GameAssetsStatus};

const LOG: Scope = Scope::new("game_assets");

/// `DiscSource`: `{ kind: "folder", path }` or `{ kind: "iso", path, dolphinToolPath }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscSource {
    Folder { path: String },
    Iso { path: String, dolphin_tool_path: String },
}

impl DiscSource {
    /// `disc.kind`.
    pub fn kind(&self) -> &'static str {
        match self {
            DiscSource::Folder { .. } => "folder",
            DiscSource::Iso { .. } => "iso",
        }
    }

    /// `disc.path`.
    pub fn path(&self) -> &str {
        match self {
            DiscSource::Folder { path } | DiscSource::Iso { path, .. } => path,
        }
    }
}

/// `onProgress(done, total, label)`.
pub type OnProgress = Arc<dyn Fn(u32, u32, &str) + Send + Sync>;

/// `ExtractOptions`.
#[derive(Clone)]
pub struct ExtractOptions {
    pub disc: DiscSource,
    pub sd_raw_path: Option<String>,
    pub cache_dir: String,
    pub on_progress: Option<OnProgress>,
}

/// `ExtractFn`: the manifest, or what the extraction threw.
pub type ExtractFn = Arc<dyn Fn(ExtractOptions) -> BoxFuture<'static, IpcResult<GameAssetManifest>> + Send + Sync>;

/// `Omit<ExtractOptions, "onProgress">`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillMissingOptions {
    pub disc: DiscSource,
    pub sd_raw_path: Option<String>,
    pub cache_dir: String,
}

/// `FillMissingFn`.
///
/// Adds what a cache made by an older launcher lacks or has out of date (the sound effects) to the manifest in
/// `cacheDir`, keeping the rest. Returns the updated manifest (`None`, null, if there is none).
pub type FillMissingFn =
    Arc<dyn Fn(FillMissingOptions) -> BoxFuture<'static, IpcResult<Option<GameAssetManifest>>> + Send + Sync>;

/// What `SourceResolver` resolves to: `{ disc, sdRawPath? }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sources {
    pub disc: DiscSource,
    pub sd_raw_path: Option<String>,
}

/// `SourceResolver`: where the assets come from right now; `None` (null) when no disc is set (fallback look).
pub type SourceResolver = Arc<dyn Fn() -> BoxFuture<'static, IpcResult<Option<Sources>>> + Send + Sync>;

/// `needsFill`: whether a cached manifest needs fillMissing. It can throw (a manifest changed by hand).
pub type NeedsFill = Arc<dyn Fn(&GameAssetManifest) -> IpcResult<bool> + Send + Sync>;

/// A `SourceResolver` of an async closure.
pub fn source_resolver<F, Fut>(f: F) -> SourceResolver
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = IpcResult<Option<Sources>>> + Send + 'static,
{
    Arc::new(move || f().boxed())
}

/// An `ExtractFn` of an async closure.
pub fn extract_fn<F, Fut>(f: F) -> ExtractFn
where
    F: Fn(ExtractOptions) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = IpcResult<GameAssetManifest>> + Send + 'static,
{
    Arc::new(move |opts| f(opts).boxed())
}

/// A `FillMissingFn` of an async closure.
pub fn fill_missing_fn<F, Fut>(f: F) -> FillMissingFn
where
    F: Fn(FillMissingOptions) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = IpcResult<Option<GameAssetManifest>>> + Send + 'static,
{
    Arc::new(move |opts| f(opts).boxed())
}

/// Bump when the catalog or decoders change in a way that needs a re-extraction.
pub const EXTRACTION_VERSION: u32 = 2;

const SOURCES_FILE: &str = "sources.json";
const MANIFEST_FILE: &str = "manifest.json";

/// `SourceStamp`, as sources.json holds it:
/// `{ version, disc: { kind, path, size?, mtimeMs? }, sd?: { path, size, mtimeMs } }`.
type SourceStamp = Value;

/// A refresh that runs: every caller gets the one answer (a shared promise).
pub type Refresh = Shared<BoxFuture<'static, IpcResult<GameAssetsState>>>;

type Listener = Arc<dyn Fn(&GameAssetsState) + Send + Sync>;

/// Owns the extracted asset cache: decides when to (re)extract, runs the
/// extractor, and reports the state to the renderer.
pub struct GameAssetsManager {
    pub cache_dir: String,
    resolve_sources: SourceResolver,
    extract: ExtractFn,
    fill_missing: Option<FillMissingFn>,
    /// Whether a cached manifest needs fillMissing (by default: no sounds, item icons or stage icons).
    needs_fill: NeedsFill,
    state: Mutex<GameAssetsState>,
    running: Mutex<Option<Refresh>>,
    listeners: Mutex<Vec<(u64, Listener)>>,
    next_listener: AtomicU64,
}

/// What `onStateChange` returns: call it to stop listening.
pub type Unsubscribe = Box<dyn FnOnce() + Send + Sync>;

impl GameAssetsManager {
    /// `new GameAssetsManager(cacheDir, resolveSources, extract, fillMissing?, needsFill?)`.
    pub fn new(
        cache_dir: impl Into<String>,
        resolve_sources: SourceResolver,
        extract: ExtractFn,
        fill_missing: Option<FillMissingFn>,
        needs_fill: Option<NeedsFill>,
    ) -> Arc<Self> {
        Arc::new(Self {
            cache_dir: cache_dir.into(),
            resolve_sources,
            extract,
            fill_missing,
            // (m) => !m.sounds || !m.items || !m.stages
            needs_fill: needs_fill.unwrap_or_else(|| {
                Arc::new(|m| Ok(!js::truthy(m.get("sounds")) || !js::truthy(m.get("items")) || !js::truthy(m.get("stages"))))
            }),
            state: Mutex::new(GameAssetsState::new(GameAssetsStatus::None, Value::Null)),
            running: Mutex::new(None),
            listeners: Mutex::new(Vec::new()),
            next_listener: AtomicU64::new(0),
        })
    }

    pub fn get_state(&self) -> GameAssetsState {
        self.state.lock().unwrap().clone()
    }

    /// Resolves once no extraction runs (one empties the cache folder first).
    pub async fn idle(&self) {
        let running = self.running.lock().unwrap().clone();
        if let Some(running) = running {
            let _ = running.await;
        }
    }

    pub fn on_state_change(self: &Arc<Self>, listener: impl Fn(&GameAssetsState) + Send + Sync + 'static) -> Unsubscribe {
        let id = self.next_listener.fetch_add(1, Ordering::Relaxed);
        self.listeners.lock().unwrap().push((id, Arc::new(listener)));
        let this = Arc::downgrade(self);
        Box::new(move || {
            if let Some(this) = this.upgrade() {
                this.listeners.lock().unwrap().retain(|(other, _)| *other != id);
            }
        })
    }

    /// Loads the cached manifest if it still matches the current sources, and
    /// extracts otherwise. With no disc set it clears to the fallback look.
    ///
    /// `force` is `{ force: true }`. The work starts with the call (not when
    /// the answer is awaited) and goes on if nobody waits for it; a call while one runs gets that
    /// one's answer. Needs the tokio runtime.
    pub fn refresh(self: &Arc<Self>, force: bool) -> Refresh {
        let mut running = self.running.lock().unwrap();
        if let Some(running) = running.as_ref() {
            return running.clone();
        }
        let this = self.clone();
        let task = tokio::spawn(async move {
            let result = this.clone().refresh_now(force).await;
            *this.running.lock().unwrap() = None;
            result
        });
        let refresh: Refresh = async move {
            match task.await {
                Ok(result) => result,
                Err(err) => Err(IpcError::new(err.to_string())),
            }
        }
        .boxed()
        .shared();
        *running = Some(refresh.clone());
        refresh
    }

    async fn refresh_now(self: Arc<Self>, force: bool) -> IpcResult<GameAssetsState> {
        let Some(sources) = (self.resolve_sources)().await? else {
            self.set_state(GameAssetsState::new(GameAssetsStatus::None, Value::Null));
            return Ok(self.get_state());
        };

        let stamp = {
            let sources = sources.clone();
            js::blocking(move || make_stamp(&sources.disc, sources.sd_raw_path.as_deref())).await?
        };
        if !force {
            if let Some(cached) = self.load_cached(&stamp).await {
                self.set_state(GameAssetsState::new(GameAssetsStatus::Ready, cached.clone()));
                if self.fill_missing.is_some() && (self.needs_fill)(&cached)? {
                    self.fill_missing_now(&sources).await;
                }
                return Ok(self.get_state());
            }
        }

        let manifest = self.get_state().manifest;
        self.set_state(GameAssetsState {
            status: GameAssetsStatus::Extracting,
            manifest,
            progress: Some(GameAssetsProgress { done: 0, total: 1, label: String::new() }),
            error: None,
        });
        let started = ppo_common::js::date_now();
        if let Err(err) = self.extract_now(&sources, &stamp, started).await {
            let message = err.message;
            LOG.error(format!("Asset extraction failed: {message}"));
            self.set_state(GameAssetsState {
                status: GameAssetsStatus::Error,
                manifest: Value::Null,
                progress: None,
                error: Some(message),
            });
        }
        Ok(self.get_state())
    }

    /// The extraction part of `_refresh`.
    async fn extract_now(self: &Arc<Self>, sources: &Sources, stamp: &SourceStamp, started: f64) -> IpcResult<()> {
        // Start from an empty cache so assets from another disc never linger.
        ppo_common::node_fs::rm(&self.cache_dir, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() })
            .await
            .map_err(js::node)?;
        {
            let cache_dir = self.cache_dir.clone();
            js::blocking(move || js::mkdir_recursive_sync(&cache_dir).map_err(js::node)).await?;
        }
        let this = self.clone();
        let manifest = (self.extract)(ExtractOptions {
            disc: sources.disc.clone(),
            sd_raw_path: sources.sd_raw_path.clone(),
            cache_dir: self.cache_dir.clone(),
            on_progress: Some(Arc::new(move |done, total, label| {
                let mut state = this.get_state();
                state.progress = Some(GameAssetsProgress { done, total, label: label.to_string() });
                this.set_state(state);
            })),
        })
        .await?;
        {
            let file = node_path::join(&[&self.cache_dir, SOURCES_FILE]);
            let text = js::json_stringify_pretty(stamp);
            js::blocking(move || js::write_file_sync(&file, text.as_bytes()).map_err(js::node)).await?;
        }
        // manifest.missing.length > 0
        let missing = match manifest.get("missing") {
            None => return Err(IpcError::named("TypeError", "Cannot read properties of undefined (reading 'length')")),
            Some(Value::Null) => {
                return Err(IpcError::named("TypeError", "Cannot read properties of null (reading 'length')"))
            }
            Some(Value::Array(list)) if !list.is_empty() => Some(js::js_join(list, ", ")),
            // What has a length and is no list: a text, or an object with a `length` of its own.
            Some(Value::String(s)) if !s.is_empty() => {
                return Err(IpcError::named("TypeError", "manifest.missing.join is not a function"))
            }
            Some(Value::Object(map)) if map.get("length").is_some_and(|length| js::to_number(length) > 0.0) => {
                return Err(IpcError::named("TypeError", "manifest.missing.join is not a function"))
            }
            Some(_) => None,
        };
        if let Some(missing) = missing {
            LOG.warn(format!("Assets not found: {missing}"));
        }
        if let Some(Value::Array(warnings)) = manifest.get("warnings").filter(|w| js::truthy(w.get(0))) {
            LOG.warn(format!("Assets with something wrong: {}", js::js_join(warnings, "; ")));
        }
        LOG.info(format!(
            "Extracted the game assets from {}{} in {} s",
            sources.disc.kind(),
            if sources.sd_raw_path.as_deref().is_some_and(|p| !p.is_empty()) { " and the SD card" } else { "" },
            ppo_common::js::to_fixed((ppo_common::js::date_now() - started) / 1000.0, 1),
        ));
        self.set_state(GameAssetsState::new(GameAssetsStatus::Ready, manifest));
        Ok(())
    }

    /// Extracts missing or outdated sound effects into a cache, instead of extracting everything again.
    async fn fill_missing_now(&self, sources: &Sources) {
        let Some(fill_missing) = &self.fill_missing else { return };
        let filled = async {
            let manifest = fill_missing(FillMissingOptions {
                disc: sources.disc.clone(),
                sd_raw_path: sources.sd_raw_path.clone(),
                cache_dir: self.cache_dir.clone(),
            })
            .await?;
            if let Some(manifest) = manifest {
                let sounds = missing_sounds(&manifest)?;
                if !sounds.is_empty() {
                    LOG.warn(format!("Sounds not found: {}", sounds.join(", ")));
                }
                self.set_state(GameAssetsState::new(GameAssetsStatus::Ready, manifest));
            }
            Ok::<(), IpcError>(())
        };
        if let Err(err) = filled.await {
            LOG.warn(format!("Could not add the sound effects to the asset cache: {}", err.message));
        }
    }

    async fn load_cached(&self, stamp: &SourceStamp) -> Option<GameAssetManifest> {
        let cache_dir = self.cache_dir.clone();
        let stamp = js::json_stringify(stamp);
        let cached = tokio::task::spawn_blocking(move || {
            let saved = js::json_parse(&js::read_text_sync(&node_path::join(&[&cache_dir, SOURCES_FILE]))?)?;
            if js::json_stringify(&saved) != stamp {
                return None;
            }
            js::json_parse(&js::read_text_sync(&node_path::join(&[&cache_dir, MANIFEST_FILE]))?)
        })
        .await
        .ok()
        .flatten()?;
        // `if (cached)`: a manifest.json that holds null, false, 0 or "" is none.
        js::truthy(Some(&cached)).then_some(cached)
    }

    fn set_state(&self, state: GameAssetsState) {
        *self.state.lock().unwrap() = state.clone();
        // (Called with no lock held: a listener may ask for the state, or stop listening.)
        let listeners: Vec<Listener> = self.listeners.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener(&state);
        }
    }
}

/// `manifest.missing.filter((m) => m.startsWith("sound:"))`, after
/// `manifest.missing.some((m) => m.startsWith("sound:"))` had its say: empty when there is none, and
/// the `TypeError` of a `missing` that is no list of texts.
fn missing_sounds(manifest: &GameAssetManifest) -> IpcResult<Vec<String>> {
    let type_error = |message: &str| IpcError::named("TypeError", message);
    let list = match manifest.get("missing") {
        None => return Err(type_error("Cannot read properties of undefined (reading 'some')")),
        Some(Value::Null) => return Err(type_error("Cannot read properties of null (reading 'some')")),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(type_error("manifest.missing.some is not a function")),
    };
    let starts = |m: &Value| match m {
        Value::String(s) => Ok(s.starts_with("sound:")),
        Value::Null => Err(type_error("Cannot read properties of null (reading 'startsWith')")),
        _ => Err(type_error("m.startsWith is not a function")),
    };
    // `some` stops at the first sound; `filter` then looks at every entry.
    let mut any = false;
    for m in list {
        if starts(m)? {
            any = true;
            break;
        }
    }
    if !any {
        return Ok(Vec::new());
    }
    let mut sounds = Vec::new();
    for m in list {
        if starts(m)? {
            sounds.push(js::to_js_string(m));
        }
    }
    Ok(sounds)
}

fn make_stamp(disc: &DiscSource, sd_raw_path: Option<&str>) -> IpcResult<SourceStamp> {
    let mut stamp = Map::new();
    stamp.insert("version".into(), Value::from(EXTRACTION_VERSION));
    let mut of_disc = Map::new();
    of_disc.insert("kind".into(), Value::from(disc.kind()));
    of_disc.insert("path".into(), Value::from(disc.path()));
    if let DiscSource::Iso { path, .. } = disc {
        let s = js::stat_sync(path).map_err(js::node)?;
        of_disc.insert("size".into(), js::json_number(s.size));
        of_disc.insert("mtimeMs".into(), js::json_number(s.mtime_ms));
    }
    stamp.insert("disc".into(), Value::Object(of_disc));
    if let Some(sd_raw_path) = sd_raw_path.filter(|p| js::exists_sync(p)) {
        let s = js::stat_sync(sd_raw_path).map_err(js::node)?;
        let mut sd = Map::new();
        sd.insert("path".into(), Value::from(sd_raw_path));
        sd.insert("size".into(), js::json_number(s.size));
        sd.insert("mtimeMs".into(), js::json_number(s.mtime_ms));
        stamp.insert("sd".into(), Value::Object(sd));
    }
    Ok(Value::Object(stamp))
}
