//! A replay's highlights and L+R+Z clips for its stats page (DESIGN.md §1): found on demand, off
//! the async tasks, one replay at a time, and kept in replays.sqlite (`highlight_cache`) by file
//! (path, size, modification time), detector version and what was looked for (the clip hotkey of
//! the game's time included, common/clip_hotkey).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_common::clip_hotkey::{clip_buttons_at, DEFAULT_CLIP_BUTTONS};
use ppo_core::log::Scope;
use ppo_database::schema::HighlightCacheRecord;
use ppo_database::sqlite::{run, Param, Statement};
use ppo_database::{Database, DatabaseError};
use serde_json::Value;

use super::analyze_replay::{has_forms, AnalyzeOptions, ClipPlayers};
use super::detect_highlights::DETECTOR_VERSION;
use super::highlights_worker::{analyze_replay_in, calculate_stats_in, create_highlights_worker, HighlightsWorker, WorkerError};
use super::types::ReplayHighlights;
use ppo_common::node_error::NodeError as NodeFsError;
use ppo_common::node_fs::time_ms;
use crate::replay_format::{read_replay_header, ReplayMeta};
use crate::stats::brawl_stats::Stats;
use crate::js;
use ppo_common::js_date;

const LOG: Scope = Scope::new("highlights");

/// Version 7 only added Zelda/Sheik forms to highlights: a version 6 result of a game without a
/// Zelda or a Sheik is the same, and is kept rather than every replay being read again.
fn same_as_current(version: i64, result: &ReplayHighlights) -> bool {
    version == DETECTOR_VERSION || (version == 6 && !result.players.iter().any(|p| has_forms(p.character_id)))
}

/// Whose L+R+Z presses make clips: only the recording player's (this machine's), so an opponent
/// can't put clips in someone else's replays.
pub const CLIP_PLAYERS: ClipPlayers = ClipPlayers::Local;

/// The worker goes after this long without a request.
pub const WORKER_IDLE_MS: u64 = 2 * 60_000;

#[derive(Debug, Clone, PartialEq)]
pub struct HighlightSettings {
    pub detect_highlights: bool,
    pub clip_on_lrz: bool,
    /// The stored setting as it is (common/clip_hotkey: entries that are not hotkeys are skipped).
    pub clip_hotkeys: Vec<Value>,
}

/// L+R+Z's key is the one from before the hotkey could change: those rows stay.
fn mode_key(o: &AnalyzeOptions) -> String {
    let mut key = String::new();
    if o.highlights {
        key.push('h');
    }
    if o.clips {
        key.push_str(match o.clip_players {
            ClipPlayers::Local => "c-local",
            ClipPlayers::All => "c-all",
        });
        if let Some(buttons) = o.clip_buttons.filter(|buttons| *buttons != DEFAULT_CLIP_BUTTONS) {
            key.push_str(&format!("-{buttons:x}"));
        }
    }
    key
}

/// What `get_highlights` and `get_stats` fail with (their rejections).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HighlightsError {
    /// The replay's file could not be looked at (`stat`).
    Fs(NodeFsError),
    /// The replay database could not be opened.
    Database(DatabaseError),
    /// The replay could not be read (stats), or the work broke.
    Worker(WorkerError),
}

impl HighlightsError {
    /// `err.message`.
    pub fn message(&self) -> String {
        match self {
            HighlightsError::Fs(e) => e.message.clone(),
            HighlightsError::Database(e) => {
                let text = e.to_string();
                text.split_once(": ").map(|(_, message)| message.to_string()).unwrap_or(text)
            }
            HighlightsError::Worker(e) => e.message().to_string(),
        }
    }
}

impl std::fmt::Display for HighlightsError {
    /// `String(err)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HighlightsError::Fs(e) => write!(f, "Error: {}", e.message),
            HighlightsError::Database(e) => write!(f, "{e}"),
            HighlightsError::Worker(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for HighlightsError {}

/// The replay database once it is open (a shared future).
pub type DatabasePromise = Shared<BoxFuture<'static, Result<Database, DatabaseError>>>;

/// A database that is open already, as a [`DatabasePromise`].
pub fn opened(db: Database) -> DatabasePromise {
    async move { Ok(db) }.boxed().shared()
}

type Loading = Shared<BoxFuture<'static, Result<ReplayHighlights, HighlightsError>>>;

struct Inner {
    db: DatabasePromise,
    settings: Box<dyn Fn() -> HighlightSettings + Send + Sync>,
    /// One replay at a time.
    queue: tokio::sync::Mutex<()>,
    in_flight: Mutex<HashMap<String, Loading>>,
    /// Replays' start times (ms), by path, size and modification time: which clip hotkey was theirs.
    start_times: Mutex<HashMap<String, Option<f64>>>,
    /// `this.worker`: `None` when there is none; `Some(None)` when it could not start (the work is
    /// then done without it until the idle timer clears this).
    worker: Mutex<Option<Option<Arc<HighlightsWorker>>>>,
    /// `this.idleTimer`.
    idle_timer: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// `WORKER_IDLE_MS`; `None` (the tests): the timer is not set, `end_idle_worker` does its work.
    worker_idle: Option<std::time::Duration>,
    /// For the tests: the worker cannot start, with this message.
    worker_start_error: Mutex<Option<String>>,
}

/// Clones are the same service.
#[derive(Clone)]
pub struct HighlightService {
    inner: Arc<Inner>,
}

/// `stat(fullPath)`: the file's size and `Math.floor(mtimeMs)`.
async fn stat(full_path: &str) -> Result<(f64, f64), NodeFsError> {
    let path = full_path.to_string();
    // (On Windows Node gives libuv the path made absolute, `path.toNamespacedPath`, and its error
    // names that path: `stat 'D:\launcher\x'` for "x"; an empty path stays empty.)
    #[cfg(windows)]
    let full_path = &if full_path.is_empty() { String::new() } else { ppo_common::node_path::resolve(&[full_path]) };
    let result = tokio::task::spawn_blocking(move || ppo_common::fs_stat::metadata(&path)).await;
    let metadata = match result {
        Ok(Ok(metadata)) => metadata,
        Ok(Err(err)) => return Err(NodeFsError::from_io(&err, "stat", full_path)),
        Err(err) => return Err(NodeFsError::from_io(&std::io::Error::other(err.to_string()), "stat", full_path)),
    };
    let mtime = metadata.modified().map(time_ms).unwrap_or(0.0);
    Ok((metadata.len() as f64, mtime.floor()))
}

/// `stat`'s numbers, read on the calling thread.
pub fn size_and_time(full_path: &str) -> std::io::Result<(f64, f64)> {
    let metadata = ppo_common::fs_stat::metadata(full_path)?;
    Ok((metadata.len() as f64, metadata.modified().map(time_ms).unwrap_or(0.0).floor()))
}

/// `readReplayHeader(fullPath).then((h) => h.meta, () => null)`.
async fn read_meta(full_path: &str) -> Option<ReplayMeta> {
    let path = full_path.to_string();
    tokio::task::spawn_blocking(move || read_replay_header(&path).ok().map(|header| header.meta)).await.ok().flatten()
}

/// What a cached row's `result` is: a result, nothing (`null` and the other values
/// that are false to JavaScript, or a result of a detector version that is not taken), or the text
/// of what it throws on.
enum Stored {
    Result(Box<ReplayHighlights>),
    Nothing,
    Unreadable(String),
}

/// `JSON.parse(row.result)`, `sameAsCurrent(row.detector_version, result)` and the recorder's and
/// build's assignment of `fromCache`, for a row of this file, size, time and mode. What they throw
/// is V8's text: the SyntaxError of JSON.parse; reading `players` of a version 6 result that has
/// none, or a player that is null; and the assignment to a result that is a number, a text or
/// `true` (the module is strict). The name in "... is not a function" is the minified one of the
/// function's parameter (`e`; the source's is `result`).
fn stored_result(text: &str, detector_version: i64) -> Stored {
    use ppo_common::js_value::JsValue;
    let value = match ppo_common::js_json::parse(text) {
        Ok(value) => value,
        Err(message) => return Stored::Unreadable(format!("SyntaxError: {message}")),
    };
    let falsy = match &value {
        JsValue::Undefined | JsValue::Null => true,
        JsValue::Bool(b) => !b,
        JsValue::Number(n) => *n == 0.0 || n.is_nan(),
        JsValue::String(s) => s.is_empty(),
        _ => false,
    };
    if falsy {
        return Stored::Nothing;
    }
    // sameAsCurrent: version === DETECTOR_VERSION || (version === 6 && !result.players.some((p) => hasForms(p.characterId)))
    if detector_version != DETECTOR_VERSION {
        if detector_version != 6 {
            return Stored::Nothing;
        }
        let players = match &value {
            JsValue::Object(object) => object.get("players").cloned().unwrap_or(JsValue::Undefined),
            _ => JsValue::Undefined,
        };
        match &players {
            JsValue::Undefined => return Stored::Unreadable("TypeError: Cannot read properties of undefined (reading 'some')".into()),
            JsValue::Null => return Stored::Unreadable("TypeError: Cannot read properties of null (reading 'some')".into()),
            JsValue::Array(players) => {
                if players.iter().any(|p| matches!(p, JsValue::Null)) {
                    // (`some` stops at the first player with a form: a null after one is not read.)
                    let first_null = players.iter().position(|p| matches!(p, JsValue::Null)).unwrap_or(0);
                    let form_before = players[..first_null].iter().any(|p| match p {
                        // hasForms(characterId): `===` a form's id.
                        JsValue::Object(o) => matches!(o.get("characterId"), Some(JsValue::Number(id)) if id.fract() == 0.0 && has_forms(*id as i64)),
                        _ => false,
                    });
                    if !form_before {
                        return Stored::Unreadable("TypeError: Cannot read properties of null (reading 'characterId')".into());
                    }
                }
            }
            _ => return Stored::Unreadable("TypeError: e.players.some is not a function".into()),
        }
    }
    // result.recorderPort = ...: a property of a primitive cannot be made in strict code.
    match &value {
        JsValue::Number(n) => {
            return Stored::Unreadable(format!("TypeError: Cannot create property 'recorderPort' on number '{}'", js::number_to_string(*n)))
        }
        JsValue::String(s) => return Stored::Unreadable(format!("TypeError: Cannot create property 'recorderPort' on string '{s}'")),
        JsValue::Bool(_) => return Stored::Unreadable("TypeError: Cannot create property 'recorderPort' on boolean 'true'".into()),
        _ => {}
    }
    match ReplayHighlights::from_stored(text) {
        Some(result) => Stored::Result(Box::new(result)),
        // An object or a list that is no result (only a row changed by hand): logged and found again,
        // as `ReplayHighlights` cannot carry it.
        None => Stored::Unreadable("TypeError: the stored result is not a replay's highlights".into()),
    }
}

impl HighlightService {
    pub fn new(db: DatabasePromise, settings: impl Fn() -> HighlightSettings + Send + Sync + 'static) -> Self {
        Self::with_worker_idle(db, settings, Some(std::time::Duration::from_millis(WORKER_IDLE_MS)))
    }

    /// For the tests: the worker's idle time (`None`: no timer; `end_idle_worker` is it).
    #[doc(hidden)]
    pub fn with_worker_idle(
        db: DatabasePromise,
        settings: impl Fn() -> HighlightSettings + Send + Sync + 'static,
        worker_idle: Option<std::time::Duration>,
    ) -> Self {
        HighlightService {
            inner: Arc::new(Inner {
                db,
                settings: Box::new(settings),
                queue: tokio::sync::Mutex::new(()),
                in_flight: Mutex::new(HashMap::new()),
                start_times: Mutex::new(HashMap::new()),
                worker: Mutex::new(None),
                idle_timer: Mutex::new(None),
                worker_idle,
                worker_start_error: Mutex::new(None),
            }),
        }
    }

    /// For the tests: the next worker cannot start (`Some(message)`), or can again (`None`).
    #[doc(hidden)]
    pub fn fail_worker_start(&self, message: Option<&str>) {
        *self.inner.worker_start_error.lock().unwrap() = message.map(String::from);
    }

    /// `getWorker()`: the idle timer is cleared, and the worker made if there is none.
    fn get_worker(&self) -> Option<Arc<HighlightsWorker>> {
        if let Some(timer) = self.inner.idle_timer.lock().unwrap().take() {
            timer.abort();
        }
        let mut worker = self.inner.worker.lock().unwrap();
        if worker.is_none() {
            let fail = self.inner.worker_start_error.lock().unwrap().clone();
            *worker = Some(match create_highlights_worker(fail.as_deref()) {
                Ok(made) => Some(Arc::new(made)),
                Err(err) => {
                    LOG.error(format!("highlights worker: {err}; finding them on the main thread"));
                    None
                }
            });
        }
        worker.clone().flatten()
    }

    /// `armIdle()`: after each call, the worker goes when no other call comes within the idle time.
    fn arm_idle(&self) {
        let mut timer = self.inner.idle_timer.lock().unwrap();
        if let Some(timer) = timer.take() {
            timer.abort();
        }
        let Some(idle) = self.inner.worker_idle else {
            return;
        };
        let service = self.clone();
        *timer = Some(tokio::spawn(async move {
            tokio::time::sleep(idle).await;
            // (Fired: no longer the timer to clear.)
            drop(service.inner.idle_timer.lock().unwrap().take());
            service.end_idle_worker().await;
        }));
    }

    /// What the idle timer does when it fires: the worker is forgotten and ended.
    #[doc(hidden)]
    pub async fn end_idle_worker(&self) {
        let worker = self.inner.worker.lock().unwrap().take();
        if let Some(Some(worker)) = worker {
            worker.terminate().await;
        }
    }

    /// register_worker's `app.on("quit", terminateWorker)`: the worker, if there is one, ends.
    pub async fn quit(&self) {
        let worker = self.inner.worker.lock().unwrap().clone().flatten();
        if let Some(worker) = worker {
            worker.terminate().await;
        }
    }

    fn settings(&self) -> HighlightSettings {
        (self.inner.settings)()
    }

    /// What to look for in `full_path`: the clip hotkey is the one of the game's start (else of the
    /// file's last write).
    async fn options(&self, full_path: &str, size: f64, mtime: f64) -> AnalyzeOptions {
        let s = self.settings();
        let mut options =
            AnalyzeOptions { highlights: s.detect_highlights, clips: s.clip_on_lrz, clip_players: CLIP_PLAYERS, clip_buttons: None };
        if s.clip_on_lrz && !s.clip_hotkeys.is_empty() {
            let start_time = self.start_time(full_path, size, mtime).await;
            options.clip_buttons = Some(clip_buttons_at(&s.clip_hotkeys, start_time.unwrap_or(mtime)));
        }
        options
    }

    async fn start_time(&self, full_path: &str, size: f64, mtime: f64) -> Option<f64> {
        let key = format!("{full_path}\n{}\n{}", js::number_to_string(size), js::number_to_string(mtime));
        if let Some(known) = self.inner.start_times.lock().unwrap().get(&key) {
            return *known;
        }
        let start_time = read_meta(full_path)
            .await
            .and_then(|meta| meta.start_time)
            .filter(|text| !text.is_empty())
            .map(|text| js_date::date_parse(&text, &js_date::local_zone()));
        self.inner.start_times.lock().unwrap().insert(key, start_time);
        start_time
    }

    /// What is cached for `full_path` (as this file, detector and settings are now), or `None`:
    /// nothing is found here.
    pub async fn cached(&self, full_path: &str) -> Option<ReplayHighlights> {
        let s = self.settings();
        if !s.detect_highlights && !s.clip_on_lrz {
            return None;
        }
        let (size, mtime) = stat(full_path).await.ok()?;
        let options = self.options(full_path, size, mtime).await;
        self.from_cache(full_path, size, mtime, &mode_key(&options)).await.ok().flatten()
    }

    /// (Fails only when the database could not be opened.)
    async fn from_cache(&self, full_path: &str, size: f64, mtime: f64, mode: &str) -> Result<Option<ReplayHighlights>, DatabaseError> {
        let db = self.inner.db.clone().await?;
        match self.read_cache(&db, full_path, size, mtime, mode).await {
            Ok(result) => Ok(result),
            Err(text) => {
                LOG.warn(format!("highlight cache: {text}"));
                Ok(None)
            }
        }
    }

    /// The cache read's `try` block: what it throws is the text of the log line.
    async fn read_cache(&self, db: &Database, full_path: &str, size: f64, mtime: f64, mode: &str) -> Result<Option<ReplayHighlights>, String> {
        let path = full_path.to_string();
        let rows = db
            .call(move |db| {
                HighlightCacheRecord::all(db, &Statement::new("select * from \"highlight_cache\" where \"path\" = ?", vec![Param::text(path)]))
            })
            .await
            .map_err(|err| err.to_string())?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        if row.size_bytes as f64 != size || row.mtime_ms != mtime || row.mode != mode {
            return Ok(None);
        }
        let mut result = match stored_result(&row.result, row.detector_version) {
            Stored::Result(result) => *result,
            Stored::Nothing => return Ok(None),
            Stored::Unreadable(text) => return Err(text),
        };
        if !same_as_current(row.detector_version, &result) {
            return Ok(None);
        }
        // Cached before the recorder or the build was kept: from the replay's header, once.
        let no_error = result.error.as_deref().is_none_or(str::is_empty);
        if (result.recorder_port.is_none() || result.game_build.is_none()) && no_error {
            let meta = read_meta(full_path).await;
            if result.recorder_port.is_none() {
                result.recorder_port = Some(meta.as_ref().and_then(|meta| meta.recorder_port));
            }
            result.game_build = Some(meta.and_then(|meta| meta.game_build));
            // (The stored object with the two keys set: a key it had keeps its place.)
            if let Some(stored) = result.stored.as_mut() {
                stored.insert("recorderPort".into(), serde_json::json!(result.recorder_port.flatten()));
                stored.insert("gameBuild".into(), serde_json::json!(result.game_build.clone().flatten()));
            }
            let (text, path) = (result.to_json(), full_path.to_string());
            db.call(move |db| {
                run(
                    db,
                    &Statement::new("update \"highlight_cache\" set \"result\" = ? where \"path\" = ?", vec![Param::text(text), Param::text(path)]),
                )
            })
            .await
            .map_err(|err| err.to_string())?;
        }
        Ok(Some(result))
    }

    /// A replay's highlights and clips: from the cache, else found now (and cached). Callers asking
    /// for the same replay under the same settings while it is being found share one answer.
    pub async fn get_highlights(&self, full_path: &str) -> Result<ReplayHighlights, HighlightsError> {
        let s = self.settings();
        let key = format!(
            "{full_path}\n{}\n{}\n{}",
            s.detect_highlights,
            s.clip_on_lrz,
            js::json_stringify(&Value::Array(s.clip_hotkeys.clone()))
        );
        let loading = {
            let mut in_flight = self.inner.in_flight.lock().unwrap();
            match in_flight.get(&key) {
                Some(loading) => loading.clone(),
                None => {
                    // (Goes on by itself, as a promise does, whether or not the caller still waits.)
                    let (service, path, done_key) = (self.clone(), full_path.to_string(), key.clone());
                    let task = tokio::spawn(async move {
                        let result = service.load(&path, s).await;
                        service.inner.in_flight.lock().unwrap().remove(&done_key);
                        result
                    });
                    let loading: Loading = async move {
                        match task.await {
                            Ok(result) => result,
                            Err(err) => Err(HighlightsError::Worker(WorkerError::Broken(err.to_string()))),
                        }
                    }
                    .boxed()
                    .shared();
                    in_flight.insert(key, loading.clone());
                    loading
                }
            }
        };
        loading.await
    }

    async fn load(&self, full_path: &str, s: HighlightSettings) -> Result<ReplayHighlights, HighlightsError> {
        let empty = ReplayHighlights::empty(DETECTOR_VERSION);
        if !s.detect_highlights && !s.clip_on_lrz {
            return Ok(empty);
        }
        let (size, mtime) = stat(full_path).await.map_err(HighlightsError::Fs)?;
        let options = self.options(full_path, size, mtime).await;
        let mode = mode_key(&options);
        let db = self.inner.db.clone().await.map_err(HighlightsError::Database)?;
        if let Some(hit) = self.from_cache(full_path, size, mtime, &mode).await.map_err(HighlightsError::Database)? {
            return Ok(hit);
        }
        let result = match self.analyze(full_path, options).await {
            Ok(mut result) => {
                if options.highlights {
                    self.keep_strings(full_path, size, mtime, &result).await;
                    result.strings = Vec::new();
                }
                result
            }
            // An older replay (no fighter memory) or a damaged one: nothing to list, and not asked again.
            Err(err) => ReplayHighlights { error: Some(err.message().to_string()), ..empty },
        };
        let values = vec![
            Param::text(full_path),
            Param::number(size),
            Param::number(mtime),
            Param::Integer(DETECTOR_VERSION),
            Param::text(mode),
            Param::text(result.to_json()),
        ];
        let stored = db
            .call(move |db| {
                let mut parameters = values.clone();
                parameters.extend(values);
                run(
                    db,
                    &Statement::new(
                        "insert into \"highlight_cache\" (\"path\", \"size_bytes\", \"mtime_ms\", \"detector_version\", \"mode\", \"result\") \
                         values (?, ?, ?, ?, ?, ?) on conflict (\"path\") do update set \"path\" = ?, \"size_bytes\" = ?, \"mtime_ms\" = ?, \
                         \"detector_version\" = ?, \"mode\" = ?, \"result\" = ?",
                        parameters,
                    ),
                )
            })
            .await;
        if let Err(err) = stored {
            LOG.warn(format!("highlight cache: {err}"));
        }
        Ok(result)
    }

    /// Runs `f` on the replay database.
    pub(super) async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&ppo_database::Connection) -> Result<T, DatabaseError> + Send + 'static,
    ) -> Result<T, HighlightsError> {
        let db = self.inner.db.clone().await.map_err(HighlightsError::Database)?;
        db.call(f).await.map_err(HighlightsError::Database)
    }

    async fn keep_strings(&self, full_path: &str, size: f64, mtime: f64, found: &ReplayHighlights) {
        let (path, found) = (full_path.to_string(), found.clone());
        let date_path = path.clone();
        let date = tokio::task::spawn_blocking(move || super::all_highlights::replay_date(&date_path)).await.unwrap_or_default();
        if let Err(err) = self.call(move |db| super::strings::keep(db, &path, size, mtime, &date, &found)).await {
            LOG.warn(format!("strings of {full_path}: {err}"));
        }
    }

    /// Finds and keeps a replay's strings for the Highlights tab's filter (strings.rs), unless they are kept already.
    pub async fn find_strings(&self, full_path: &str) -> Result<(), HighlightsError> {
        let (size, mtime) = stat(full_path).await.map_err(HighlightsError::Fs)?;
        let path = full_path.to_string();
        let kept = move |db: &ppo_database::Connection| Ok(super::strings::known_one(db, &path)? == Some((size, mtime)));
        // A replay whose highlights aren't known either gets both from one reading (load, above).
        let highlights = self.get_highlights(full_path).await?;
        if self.call(kept).await? {
            return Ok(());
        }
        let options = AnalyzeOptions { highlights: true, clips: false, clip_players: CLIP_PLAYERS, clip_buttons: None };
        let found = match highlights.error.as_deref().is_none_or(str::is_empty) {
            true => self.analyze(full_path, options).await.unwrap_or(ReplayHighlights::empty(DETECTOR_VERSION)),
            // (Not to be read: no strings, and not tried again.)
            false => ReplayHighlights::empty(DETECTOR_VERSION),
        };
        self.keep_strings(full_path, size, mtime, &found).await;
        Ok(())
    }

    /// A replay's stats for its stats page (stats/brawl_stats.rs), in turn with the highlights.
    /// Not cached: a long game takes a fifth of a second.
    pub async fn get_stats(&self, full_path: &str) -> Result<Stats, HighlightsError> {
        let turn = self.inner.queue.lock().await;
        let worker = self.get_worker();
        let t0 = std::time::Instant::now();
        let stats = calculate_stats_in(worker.as_deref(), full_path.to_string()).await;
        if stats.is_ok() {
            LOG.info(format!("stats in {} ms: {full_path}", t0.elapsed().as_millis()));
        }
        drop(turn);
        self.arm_idle();
        stats.map_err(HighlightsError::Worker)
    }

    /// One replay at a time.
    async fn analyze(&self, full_path: &str, options: AnalyzeOptions) -> Result<ReplayHighlights, WorkerError> {
        let turn = self.inner.queue.lock().await;
        let worker = self.get_worker();
        let t0 = std::time::Instant::now();
        let result = analyze_replay_in(worker.as_deref(), full_path.to_string(), options).await;
        if let Ok(result) = &result {
            LOG.info(format!(
                "{} highlights, {} clips in {} ms: {full_path}",
                result.highlights.len(),
                result.clips.len(),
                t0.elapsed().as_millis()
            ));
        }
        drop(turn);
        self.arm_idle();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_key_is_what_was_looked_for() {
        let options = |highlights, clips, clip_buttons| AnalyzeOptions { highlights, clips, clip_players: CLIP_PLAYERS, clip_buttons };
        assert_eq!(mode_key(&options(true, true, None)), "hc-local");
        assert_eq!(mode_key(&options(true, true, Some(0x70))), "hc-local");
        assert_eq!(mode_key(&options(false, true, Some(0x1100))), "c-local-1100");
        assert_eq!(mode_key(&options(true, false, Some(0x1100))), "h");
        assert_eq!(mode_key(&options(false, false, None)), "");
    }

    #[test]
    fn a_version_6_result_whose_players_are_no_list_throws_the_bundles_text() {
        let text = |stored: Stored| match stored {
            Stored::Unreadable(text) => text,
            _ => String::new(),
        };
        // (The source's name is `result`: the golden file leaves this case out.)
        assert_eq!(text(stored_result(r#"{"players":"x"}"#, 6)), "TypeError: e.players.some is not a function");
        assert_eq!(text(stored_result(r#"{"players":{}}"#, 6)), "TypeError: e.players.some is not a function");
        // A player with a form ends `some` before a null after it.
        assert!(matches!(stored_result(r#"{"players":[{"characterId":14},null]}"#, 6), Stored::Unreadable(t) if t.contains("not a replay's")));
        assert!(matches!(stored_result("5", 5), Stored::Nothing));
        assert!(matches!(stored_result("0", DETECTOR_VERSION), Stored::Nothing));
    }
}
