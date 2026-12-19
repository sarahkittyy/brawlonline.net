use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono_tz::Tz;
use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_common::chunk::chunk;
use ppo_core::Scope;
use ppo_database::database::transaction;
use ppo_database::filters::types::{ReplayFilter, SessionFilter};
use ppo_database::repositories::{ContinuationValue, Direction, GameAndFileRecord, OrderBy, OrderField, SearchGamesOptions};
use ppo_database::schema::{FileRecord, GameRecord, PlayerRecord};
use ppo_database::sqlite::{self, capture_statements, Param, Statement};
use ppo_database::utils::{bool_to_int, bool_to_int_or_null};
use ppo_database::repositories::FileToSync;
use ppo_database::{Connection, Database, DatabaseError, FileRepository, GameRepository, PlayerRepository};
use ppo_ipc::IpcError;

use super::continuation::Continuation;
use super::infer_start_time::{infer_start_time_in, InvalidTimeValue};
use super::insert::{insert_file, insert_game, insert_player, Row};
use super::record_mapper::map_game_record_to_file_result;
use crate::extract_player_names::extract_player_names;
use crate::js;
use ppo_common::js_date;
use ppo_common::node_path;
use crate::replay_format::{read_replay_file_info, read_replay_header, ReplayEnd};
use crate::replay_indexing_pool::{ParsedFileInfo, ReplayIndexingPoolManager};
use crate::streaming_folder_service::{read_dir, stream_slp_files};
use crate::types::{FileResult, GameEnding, MatchReplay, Progress, ReplayPlayer, ReplayVersionCount, SearchGamesResult, STATS_NOT_AVAILABLE};

/// The log, without a scope.
const LOG: Scope = Scope::new("");

// A folder's view includes its subfolders (the replay folder's YYYY-MM folders): how deep and how
// many folders are indexed with it at most
const SUBFOLDER_DEPTH: usize = 4;
const MAX_FOLDERS: usize = 256;

// Batch size for processing replays - how many insertions to be done in a single transaction
const INSERT_REPLAY_BATCH_SIZE: i64 = 500;

// SQLite has a limit of 999 parameters per query (SQLITE_MAX_VARIABLE_NUMBER)
// We use a conservative batch size to stay well under this limit for DELETE and IN operations
const SQLITE_PARAM_LIMIT_BATCH_SIZE: i64 = 500;

/// What a call of the provider fails with: the database's error, or an error of the provider's own
/// (`Error`, `TypeError`, `RangeError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    Database(DatabaseError),
    Js { name: &'static str, message: String },
}

impl ProviderError {
    pub fn error(message: impl Into<String>) -> Self {
        ProviderError::Js { name: "Error", message: message.into() }
    }
}

impl fmt::Display for ProviderError {
    /// `String(err)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProviderError::Database(err) => err.fmt(f),
            // (An error made with its whole text has no name of its own.)
            ProviderError::Js { name: "", message } => f.write_str(message),
            ProviderError::Js { name, message } => write!(f, "{name}: {message}"),
        }
    }
}

impl std::error::Error for ProviderError {}

impl From<DatabaseError> for ProviderError {
    fn from(err: DatabaseError) -> Self {
        ProviderError::Database(err)
    }
}

impl From<InvalidTimeValue> for ProviderError {
    fn from(_: InvalidTimeValue) -> Self {
        ProviderError::Js { name: InvalidTimeValue::NAME, message: InvalidTimeValue::MESSAGE.to_string() }
    }
}

impl From<ProviderError> for IpcError {
    /// What the page's `invoke` rejects with: the thrown value's `String`.
    fn from(err: ProviderError) -> Self {
        match err {
            ProviderError::Js { name, message } => IpcError::named(name, message),
            ProviderError::Database(DatabaseError::Sqlite(e)) => IpcError::named("SqliteError", e.message),
            ProviderError::Database(DatabaseError::Error(message)) => IpcError::new(message),
            ProviderError::Database(DatabaseError::TypeError(message)) => IpcError::named("TypeError", message),
            // (The worker's plain object `{ code }`: "[object Object]" to the page, and the rejection's
            // log line prints the object.)
            ProviderError::Database(DatabaseError::Worker(e)) => IpcError::thrown_value("[object Object]", serde_json::json!({ "code": e.code })),
        }
    }
}

/// A step of the transaction of a file: the database's failure or one of the provider's own
/// (a start time that is no date). Inside the transaction SQLite's errors are the ones of the
/// connection, with their text.
enum InsertError {
    Database(DatabaseError),
    Other(ProviderError),
}

impl From<DatabaseError> for InsertError {
    fn from(err: DatabaseError) -> Self {
        InsertError::Database(err)
    }
}

impl InsertError {
    fn into_provider(self) -> ProviderError {
        match self {
            InsertError::Database(err) => ProviderError::Database(err),
            InsertError::Other(err) => err,
        }
    }

    /// The error of a file of a batch as the log line has it (`log.warn("Failed to add N
    /// replay(s): ", err)`, main.log's format writing the error as an argument of its own). SQLite's
    /// error is the database worker's plain object with only `code` (better-sqlite3's message is not
    /// an own enumerable field): `{ code: 'SQLITE_ERROR' }`. An Error of the provider's own is its
    /// first line (`RangeError: Invalid time value`).
    fn batch_text(self) -> String {
        match self {
            InsertError::Database(DatabaseError::Sqlite(e) | DatabaseError::Worker(e)) => format!("{{ code: '{}' }}", e.code),
            other => other.into_provider().to_string(),
        }
    }
}

/// `onProgress`.
pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

/// The shell's `trashItem(path)` (to the Recycle Bin): `Err` is the rejection's text.
pub type TrashItem = Arc<dyn Fn(String) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

type Loading = Shared<BoxFuture<'static, Result<FileResult, ProviderError>>>;

struct Inner {
    db: Database,
    worker_pool: Option<Arc<ReplayIndexingPoolManager>>,
    trash_item: TrashItem,
    current_search_request_id: AtomicU64,
    /// loadFile calls in progress by path: the stats page's two calls load the same file at once.
    loading_files: Mutex<HashMap<String, Loading>>,
    /// findReplaysForMatches' game endings by path, while the file keeps its size and time.
    endings: Mutex<HashMap<String, (String, GameEnding)>>,
    /// The time zone dates without one are read in: the system's, unless a test gave another.
    tz: Tz,
    /// For the tests: every statement run, as kysely's `log` option gave them.
    statements: Option<Arc<Mutex<Vec<Statement>>>>,
}

#[derive(Clone)]
pub struct DatabaseReplayProvider {
    inner: Arc<Inner>,
}

struct InsertedReplay {
    file_record: FileRecord,
    game_record: Option<GameRecord>,
    player_records: Vec<PlayerRecord>,
}

fn ms_since(start: Instant) -> u128 {
    start.elapsed().as_millis()
}

/// `Math.round((count / durationMs) * 1000)` as the log line writes it ("Infinity" for no time
/// taken, "NaN" for nothing in no time).
fn files_per_sec(count: usize, duration_ms: u128) -> String {
    js::number_to_string(js::math_round(count as f64 / duration_ms as f64 * 1000.0))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(answer) => answer,
        Err(err) => std::panic::resume_unwind(err.into_panic()),
    }
}

/// fs-extra's `pathExists`: `fs.access(path)` succeeds.
async fn path_exists(path: &str) -> bool {
    let path = path.to_string();
    blocking(move || ppo_common::fs_stat::metadata(path).is_ok()).await
}

/// A search's folder as the page gave it (setup.rs passes the payload's `folderPath` on as it is).
#[derive(Debug, Clone, PartialEq)]
pub enum FolderArg {
    Undefined,
    Null,
    Text(String),
    /// A value that is no text, with its `String` (the log line's): fs-extra's `pathExists` says
    /// it is not there, and `inFolderTree` fails on it.
    Other(String),
}

impl FolderArg {
    pub fn of(folder: Option<&str>) -> Self {
        folder.map_or(FolderArg::Undefined, |folder| FolderArg::Text(folder.to_string()))
    }

    /// `${folder ?? "all"}`.
    fn log_text(&self) -> &str {
        match self {
            FolderArg::Undefined | FolderArg::Null => "all",
            FolderArg::Text(text) | FolderArg::Other(text) => text,
        }
    }

    /// `folder ?? null` as the repository takes it: a value that is no text fails in
    /// `inFolderTree` (ppo-database's file_repository.rs), with the minified name.
    fn query(&self) -> Result<Option<String>, ProviderError> {
        match self {
            FolderArg::Undefined | FolderArg::Null => Ok(None),
            FolderArg::Text(text) => Ok(Some(text.clone())),
            FolderArg::Other(_) => Err(ProviderError::Js { name: "TypeError", message: "n.endsWith is not a function".into() }),
        }
    }
}

/// A search's `limit`: what `limit + 1` is in JavaScript.
#[derive(Debug, Clone, PartialEq)]
pub enum LimitArg {
    /// A number, or what `+` makes a number of (true, false, null).
    Number(f64),
    /// What `+ 1` writes after as text: a text, a list, an object, a Date (its `String`).
    Text(String),
    BigInt,
}

/// A search's `continuation` as `Continuation.fromString` reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum ContinuationArg {
    /// A falsy value: no token.
    None,
    Text(String),
    /// What `Buffer.from(value, "base64")` gave for a value that is no text.
    Bytes(Vec<u8>),
    /// `Buffer.from`'s TypeError.
    Refused(ProviderError),
}

/// A search's `orderBy` as the provider reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderArg {
    /// `None`: `orderBy` is null, whose `field` cannot be read.
    pub field: Option<OrderFieldArg>,
    /// `orderBy.direction ?? "desc"` as kysely takes it: a falsy value that is no text is no
    /// direction (SQLite's ascending), another text or a value that is no function kysely's error.
    pub direction: Result<Direction, ProviderError>,
}

/// `orderBy.field`: the column is the start time only for "startTime"; a token's value is read as
/// a number only for "lastFrame".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderFieldArg {
    pub start_time: bool,
    pub last_frame: bool,
}

impl OrderArg {
    pub fn of((field, direction): (OrderField, Option<Direction>)) -> Self {
        OrderArg {
            field: Some(OrderFieldArg { start_time: field == OrderField::StartTime, last_frame: field == OrderField::LastFrame }),
            direction: Ok(direction.unwrap_or(Direction::Desc)),
        }
    }

    fn field(&self) -> Result<OrderFieldArg, ProviderError> {
        self.field.ok_or_else(|| ProviderError::Js { name: "TypeError", message: "Cannot read properties of null (reading 'field')".into() })
    }
}

impl OrderFieldArg {
    fn column(self) -> OrderField {
        if self.start_time {
            OrderField::StartTime
        } else {
            OrderField::LastFrame
        }
    }
}

/// A search's `filters`, or the error `applyFilters` meets in them (a list that is not one, an
/// element without a `type` to read).
pub type FiltersArg = Result<Vec<ReplayFilter>, ProviderError>;

/// What `searchReplays` was given.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchArgs {
    pub folder: FolderArg,
    pub limit: LimitArg,
    pub continuation: ContinuationArg,
    pub order: OrderArg,
    pub filters: FiltersArg,
}

/// A match id of `findReplaysForMatches`, as SQLite is given it.
#[derive(Debug, Clone, PartialEq)]
pub enum MatchIdArg {
    /// A falsy value: skipped.
    Skip,
    /// The text SQLite compares the session with (a number is bound as a REAL and read with the
    /// column's text affinity), and the answer's key (`String(id)`).
    Bound { session: String, key: String },
    /// A value better-sqlite3 cannot bind (true, a list, an object, a Date).
    Unbindable,
}

/// The text of a JavaScript number bound as SQLite's REAL, as a TEXT column's affinity makes it.
pub fn sqlite_real_text(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}.0", n as i64)
    } else {
        js::number_to_string(n)
    }
}

/// The page's value of `limit + 1` as SQLite takes it in `limit ?`: text is given numeric affinity
/// (a whole number in it is that number; anything else is SQLite's "datatype mismatch", as NaN is).
fn sqlite_limit(limit: &LimitArg) -> Result<f64, ProviderError> {
    match limit {
        LimitArg::Number(n) => Ok(n + 1.0),
        LimitArg::Text(text) => {
            let text = format!("{text}1");
            let trimmed = text.trim_matches(|c: char| c.is_ascii_whitespace());
            let numeric = !trimmed.is_empty()
                && trimmed.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'));
            Ok(match trimmed.parse::<f64>() {
                Ok(n) if numeric && n.fract() == 0.0 => n,
                _ => f64::NAN,
            })
        }
        LimitArg::BigInt => {
            Err(ProviderError::Js { name: "TypeError", message: "Cannot mix BigInt and other types, use explicit conversions".into() })
        }
    }
}

impl DatabaseReplayProvider {
    pub fn new(db: Database, worker_pool: Option<Arc<ReplayIndexingPoolManager>>, trash_item: TrashItem) -> Self {
        Self::with_options(db, worker_pool, trash_item, js_date::local_zone(), None)
    }

    /// For the tests: dates read in `tz`, and every statement kept in `statements`.
    #[doc(hidden)]
    pub fn with_options(
        db: Database,
        worker_pool: Option<Arc<ReplayIndexingPoolManager>>,
        trash_item: TrashItem,
        tz: Tz,
        statements: Option<Arc<Mutex<Vec<Statement>>>>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                worker_pool,
                trash_item,
                current_search_request_id: AtomicU64::new(0),
                loading_files: Mutex::new(HashMap::new()),
                endings: Mutex::new(HashMap::new()),
                tz,
                statements,
            }),
        }
    }

    /// One call of the database (one query, or one transaction).
    async fn call<T, F>(&self, f: F) -> Result<T, DatabaseError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        let statements = self.inner.statements.clone();
        self.inner
            .db
            .call(move |db| match statements {
                Some(statements) => {
                    let (answer, ran) = capture_statements(|| f(db));
                    statements.lock().unwrap().extend(ran);
                    answer
                }
                None => f(db),
            })
            .await
    }

    /// Check if a request ID has been superseded by a newer request.
    /// `request_id`: The request ID to check (`None` means no tracking).
    /// Returns true if the request is stale and should be cancelled.
    fn is_request_superseded(&self, request_id: Option<u64>) -> bool {
        request_id.is_some_and(|id| self.inner.current_search_request_id.load(Ordering::SeqCst) != id)
    }

    /// `limit` and the order are the caller's (the defaults, `startTime` descending and no filters,
    /// are the endpoint's).
    pub async fn search_replays(
        &self,
        folder: Option<&str>,
        limit: f64,
        continuation: Option<&str>,
        order_by: (OrderField, Option<Direction>),
        filters: &[ReplayFilter],
        on_progress: Option<OnProgress>,
    ) -> Result<SearchGamesResult, ProviderError> {
        let continuation = match continuation {
            Some(text) if !text.is_empty() => ContinuationArg::Text(text.to_string()),
            _ => ContinuationArg::None,
        };
        let args = SearchArgs {
            folder: FolderArg::of(folder),
            limit: LimitArg::Number(limit),
            continuation,
            order: OrderArg::of(order_by),
            filters: Ok(filters.to_vec()),
        };
        self.search_replays_js(args, on_progress).await
    }

    /// [`DatabaseReplayProvider::search_replays`] with its arguments as the page gave them
    /// (setup.rs passes them on as they are).
    pub async fn search_replays_js(&self, args: SearchArgs, on_progress: Option<OnProgress>) -> Result<SearchGamesResult, ProviderError> {
        let SearchArgs { folder, limit, continuation, order, filters } = args;
        // Increment request ID for this search
        let request_id = self.inner.current_search_request_id.fetch_add(1, Ordering::SeqCst) + 1;
        let search_start_time = Instant::now();
        LOG.info(format!("[Request {request_id}] Starting searchReplays for folder: {}", folder.log_text()));

        let maybe_continuation_token = match continuation {
            ContinuationArg::None => None,
            ContinuationArg::Text(text) => Continuation::from_string(Some(&text)),
            ContinuationArg::Bytes(bytes) => Continuation::from_bytes(&bytes),
            ContinuationArg::Refused(err) => return Err(err),
        };
        let continuation_value = maybe_continuation_token.as_ref().map(|token| token.get_value().to_string());
        let next_id_inclusive = maybe_continuation_token.as_ref().map(Continuation::get_next_id_inclusive);
        let first_page = continuation_value.is_none() && next_id_inclusive.is_none();
        let superseded = || SearchGamesResult { files: Vec::new(), continuation: None, total_count: Some(0), game_builds: None };

        // Sync the database first (add new files, remove deleted files)
        // Only sync if we're not using continuation (i.e., first page of results) and folder is specified
        // (fs-extra's pathExists says a value that is no text is not there.)
        if let (FolderArg::Text(folder), true) = (&folder, first_page) {
            let folder = folder.as_str();
            // Only sync if the folder exists on disk
            if path_exists(folder).await {
                let sync_start_time = Instant::now();
                self.sync_folder_tree(folder, on_progress, Some(request_id)).await?;
                let sync_duration = ms_since(sync_start_time);
                LOG.info(format!("[Request {request_id}] Database sync completed in {sync_duration}ms"));

                if self.is_request_superseded(Some(request_id)) {
                    return Ok(superseded());
                }
            }
        }

        // Get total count on first page load (when there's no continuation)
        let mut total_count: Option<i64> = None;
        let mut game_builds: Option<Vec<Option<String>>> = None;
        if first_page {
            let count_start_time = Instant::now();
            let (folder_owned, filters_owned) = (folder.query()?, filters.clone()?);
            let count = self.call(move |db| GameRepository::count_games(db, folder_owned.as_deref(), &filters_owned)).await?;
            let folder_owned = folder.query()?;
            game_builds = Some(self.call(move |db| GameRepository::game_builds(db, folder_owned.as_deref())).await?);
            total_count = Some(count);
            let count_duration = ms_since(count_start_time);
            LOG.info(format!("[Request {request_id}] Count query completed in {count_duration}ms (found {count} games)"));

            if self.is_request_superseded(Some(request_id)) {
                return Ok(superseded());
            }
        }

        // Convert continuation value from string to proper type
        let typed_continuation_value: Option<ContinuationValue> = match continuation_value {
            None => None,
            Some(value) if value == "null" => None,
            Some(value) if order.field()?.last_frame => Some(ContinuationValue::Number(js::parse_int_10(&value))),
            Some(value) => Some(ContinuationValue::String(value)),
        };

        // Use GameRepository.searchGames which supports filters
        let query_start_time = Instant::now();
        // (The options' object is made before the call: `limit + 1`, then `orderBy.field`; the
        // repository then reads the folder, the filters and the direction, in that order.)
        let sql_limit = sqlite_limit(&limit)?;
        let field = order.field()?;
        let (folder_owned, filters_owned) = (folder.query()?, filters.clone()?);
        let options = SearchGamesOptions {
            limit: sql_limit,
            order_by: OrderBy { field: field.column(), direction: order.direction.clone()? },
            continuation_value: typed_continuation_value,
            next_id_inclusive,
        };
        let records =
            self.call(move |db| GameRepository::search_games(db, folder_owned.as_deref(), &filters_owned, &options)).await?;
        let query_duration = ms_since(query_start_time);
        LOG.info(format!(
            "[Request {request_id}] Search query completed in {query_duration}ms (returned {} records)",
            records.len()
        ));

        if self.is_request_superseded(Some(request_id)) {
            return Ok(superseded());
        }

        // (`records.length === limit + 1` holds for a limit that `+ 1` keeps a number only.)
        let truncate_limit = match limit {
            LimitArg::Number(n) => n,
            _ => f64::NAN,
        };
        let start_time = field.start_time;
        let (records_to_return, new_continuation) = Continuation::truncate(records, truncate_limit, |record| {
            let field = if start_time { "start_time" } else { "last_frame" };
            // (No record: `limit` is -1 and nothing was asked for.)
            let record = record.ok_or_else(|| ProviderError::Js {
                name: "TypeError",
                message: format!("Cannot read properties of undefined (reading '{field}')"),
            })?;
            let value = if start_time {
                record.start_time.clone().unwrap_or_else(|| "null".to_string())
            } else {
                record.last_frame.map_or_else(|| "null".to_string(), |frame| frame.to_string())
            };
            Ok::<_, ProviderError>((value, record._id as f64))
        })?;

        let map_start_time = Instant::now();
        let files = self.map_game_and_file_records_to_file_result(records_to_return).await?;
        let map_duration = ms_since(map_start_time);
        LOG.info(format!("[Request {request_id}] Player mapping completed in {map_duration}ms"));

        let total_duration = ms_since(search_start_time);
        LOG.info(format!("[Request {request_id}] Total searchReplays completed in {total_duration}ms"));

        Ok(SearchGamesResult { files, continuation: new_continuation, total_count, game_builds })
    }

    /// The matches' replays, in the order `Object.keys` gives an object keyed by match id (whole
    /// numbers first).
    pub async fn find_replays_for_matches(
        &self,
        match_ids: &[String],
        folders: &[String],
    ) -> Result<Vec<(String, Vec<MatchReplay>)>, ProviderError> {
        let match_ids: Vec<MatchIdArg> = match_ids
            .iter()
            .take(200)
            .map(|id| if id.is_empty() { MatchIdArg::Skip } else { MatchIdArg::Bound { session: id.clone(), key: id.clone() } })
            .collect();
        let folders: Vec<Option<String>> = folders.iter().take(16).map(|folder| Some(folder.clone())).collect();
        self.find_replays_for_matches_js(&match_ids, &folders).await
    }

    /// [`DatabaseReplayProvider::find_replays_for_matches`] with the lists as the page gave them,
    /// already cut to their first 200 and 16 (a folder that is no text is `None`: fs-extra's
    /// `pathExists` says it is not there).
    pub async fn find_replays_for_matches_js(
        &self,
        match_ids: &[MatchIdArg],
        folders: &[Option<String>],
    ) -> Result<Vec<(String, Vec<MatchReplay>)>, ProviderError> {
        // The replay folders and their month folders (Dolphin's ReplayMonthlyFolders), indexed first:
        // only files the database has can be found by match.
        for folder in folders.iter().take(16).flatten() {
            if path_exists(folder).await {
                self.sync_folder_tree(folder, None, None).await?;
            }
        }
        let mut found: HashMap<String, Vec<MatchReplay>> = HashMap::new();
        let mut keys: Vec<String> = Vec::new();
        for match_id in match_ids.iter().take(200) {
            let (session, key) = match match_id {
                MatchIdArg::Skip => continue,
                MatchIdArg::Unbindable => {
                    return Err(ProviderError::Js {
                        name: "TypeError",
                        message: "SQLite3 can only bind numbers, strings, bigints, buffers, and null".into(),
                    })
                }
                MatchIdArg::Bound { session, key } => (session.clone(), key.clone()),
            };
            let match_id = &key;
            let filters = vec![ReplayFilter::Session(SessionFilter { session_ids: vec![session], negate: None })];
            let records = self
                .call(move |db| {
                    GameRepository::get_all_file_paths(
                        db,
                        None,
                        &filters,
                        OrderBy { field: OrderField::StartTime, direction: Direction::Asc },
                    )
                })
                .await?;
            if !records.is_empty() {
                let mut replays = Vec::with_capacity(records.len());
                for record in records {
                    let file = node_path::resolve(&[&record.folder, &record.name]);
                    let ending = self.game_ending(&file).await;
                    replays.push(MatchReplay { path: file, ending });
                }
                keys.push(match_id.clone());
                found.insert(match_id.clone(), replays);
            }
        }
        Ok(js::own_keys_in_order(&keys).into_iter().filter_map(|key| found.remove(&key).map(|replays| (key, replays))).collect())
    }

    /// How a replay's game ended (its ENDG), read again only when the file changed.
    async fn game_ending(&self, file: &str) -> GameEnding {
        let path = file.to_string();
        let known = self.inner.endings.lock().unwrap().get(file).cloned();
        let read = blocking(move || {
            let info = ppo_common::fs_stat::metadata(&path).ok()?;
            let modified = info.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
            let key = format!("{}:{modified}", info.len());
            if let Some((known_key, ending)) = known {
                if known_key == key {
                    return Some((None, ending));
                }
            }
            let ending = game_ending_of(read_replay_header(&path).ok()?.end.as_ref());
            Some((Some(key), ending))
        })
        .await;
        match read {
            Some((Some(key), ending)) => {
                self.inner.endings.lock().unwrap().insert(file.to_string(), (key, ending));
                ending
            }
            Some((None, ending)) => ending,
            // Gone or not readable as a replay: no result to show.
            None => GameEnding::Unfinished,
        }
    }

    /// The games the filters keep, newest first, at most `limit` (1..=2000), with their players: Matches & Replays'
    /// lookups (a page of sets' games by match id, the games with one player). Not a search of the browser's: it
    /// indexes nothing first and no later call supersedes it.
    pub async fn list_games(&self, filters: Vec<ReplayFilter>, limit: usize) -> Result<Vec<FileResult>, ProviderError> {
        let options = SearchGamesOptions {
            limit: limit.clamp(1, 2000) as f64,
            order_by: OrderBy { field: OrderField::StartTime, direction: Direction::Desc },
            continuation_value: None,
            next_id_inclusive: None,
        };
        let records = self.call(move |db| GameRepository::search_games(db, None, &filters, &options)).await?;
        self.map_game_and_file_records_to_file_result(records).await
    }

    pub async fn search_players(&self, query: &str, limit: f64) -> Result<Vec<ReplayPlayer>, ProviderError> {
        let query = ppo_common::js::trim(query).to_string();
        let rows = self.call(move |db| PlayerRepository::search_players(db, &query, limit)).await?;
        Ok(rows
            .into_iter()
            .map(|r| ReplayPlayer {
                connect_code: r.connect_code,
                display_name: r.display_name.unwrap_or_default(),
                character_id: r.character_id,
                costume: r.character_color,
                games: r.games,
            })
            .collect())
    }

    pub async fn get_all_file_paths(
        &self,
        folder: Option<&str>,
        order_by: (OrderField, Option<Direction>),
        filters: &[ReplayFilter],
    ) -> Result<Vec<String>, ProviderError> {
        self.get_all_file_paths_js(FolderArg::of(folder), OrderArg::of(order_by), Ok(filters.to_vec())).await
    }

    /// [`DatabaseReplayProvider::get_all_file_paths`] with its arguments as the page gave them.
    pub async fn get_all_file_paths_js(&self, folder: FolderArg, order_by: OrderArg, filters: FiltersArg) -> Result<Vec<String>, ProviderError> {
        // Sync the database first (add new files, remove deleted files)
        // Only sync if folder is specified and exists on disk
        if let FolderArg::Text(folder) = &folder {
            if path_exists(folder).await {
                self.sync_folder_tree(folder, None, None).await?;
            }
        }

        // Query all file paths using the dedicated repository method
        // (`{ field: orderBy.field, ... }` is made first; the repository reads the folder, the
        // filters, then the direction.)
        let field = order_by.field()?;
        let (folder_owned, filters_owned) = (folder.query()?, filters?);
        let order = OrderBy { field: field.column(), direction: order_by.direction? };
        let records = self
            .call(move |db| GameRepository::get_all_file_paths(db, folder_owned.as_deref(), &filters_owned, order))
            .await?;

        // Return just the full paths
        Ok(records.iter().map(|record| node_path::resolve(&[&record.folder, &record.name])).collect())
    }

    pub async fn load_file(&self, file_path: &str) -> Result<FileResult, ProviderError> {
        // A file not indexed yet is inserted by the first call; a second call at the same time
        // would insert it again (SQLITE_CONSTRAINT_UNIQUE), so it waits for the first one.
        let loading = {
            let mut loading_files = self.inner.loading_files.lock().unwrap();
            match loading_files.get(file_path) {
                Some(in_progress) => in_progress.clone(),
                None => {
                    let (this, path) = (self.clone(), file_path.to_string());
                    let loading: Loading = async move {
                        let result = this.load_file_once(&path).await;
                        this.inner.loading_files.lock().unwrap().remove(&path);
                        result
                    }
                    .boxed()
                    .shared();
                    loading_files.insert(file_path.to_string(), loading.clone());
                    loading
                }
            }
        };
        loading.await
    }

    async fn load_file_once(&self, file_path: &str) -> Result<FileResult, ProviderError> {
        let filename = node_path::basename(file_path);
        let folder = node_path::dirname(file_path);

        let (folder_owned, filename_owned) = (folder.clone(), filename.clone());
        let found = self
            .call(move |db| GameRepository::find_game_by_folder_and_filename(db, &folder_owned, &filename_owned))
            .await?;

        let (game_and_file_record, player_records) = if let Some(record) = found {
            let id = record._id;
            let mut player_map = self.call(move |db| PlayerRepository::find_all_players_by_game(db, &[id])).await?;
            let players = player_map.swap_remove(&id).unwrap_or_default();
            (record, players)
        } else {
            // We haven't indexed this file before so add it to the database
            let replay = self.insert_new_replay_file(&folder, &filename).await?;
            let Some(game) = replay.game_record else {
                return Err(ProviderError::error(format!(
                    "Could not load game info from file {} at path: {file_path}",
                    replay.file_record._id
                )));
            };
            let file = replay.file_record;
            // `{ ...replay.fileRecord, ...replay.gameRecord }`
            let record = GameAndFileRecord {
                _id: game._id,
                folder: file.folder,
                name: file.name,
                size_bytes: file.size_bytes,
                birth_time: file.birth_time,
                file_id: game.file_id,
                is_ranked: game.is_ranked,
                is_teams: game.is_teams,
                stage: game.stage,
                start_time: game.start_time,
                platform: game.platform,
                console_nickname: game.console_nickname,
                mode: game.mode,
                last_frame: game.last_frame,
                timer_type: game.timer_type,
                starting_timer_secs: game.starting_timer_secs,
                session_id: game.session_id,
                game_number: game.game_number,
                tiebreak_number: game.tiebreak_number,
                pplus_release: game.pplus_release,
                game_build: game.game_build,
            };
            (record, replay.player_records)
        };

        Ok(map_game_record_to_file_result(&game_and_file_record, &player_records))
    }

    /// Ours (.brep) are computed in the highlights' worker (setup.rs, stats/brawl_stats.rs); other files have none.
    pub async fn calculate_game_stats(&self, _full_path: &str) -> Result<Option<crate::stats::brawl_stats::Stats>, ProviderError> {
        Err(ProviderError::error(STATS_NOT_AVAILABLE))
    }

    /// (`undefined`: there are no stadium stats.)
    pub async fn calculate_stadium_stats(&self, _full_path: &str) -> Result<Option<serde_json::Value>, ProviderError> {
        Ok(None)
    }

    pub async fn version_counts(&self) -> Result<Vec<ReplayVersionCount>, ProviderError> {
        let counts = self.call(GameRepository::version_counts).await?;
        Ok(counts
            .into_iter()
            .map(|count| ReplayVersionCount { game_build: count.game_build, pplus_release: count.pplus_release, count: count.count })
            .collect())
    }

    pub async fn delete_replays(&self, file_ids: &[String]) -> Result<(), ProviderError> {
        let delete_start_time = Instant::now();
        LOG.info(format!("Deleting {} replay(s) by ID", file_ids.len()));

        // Convert string IDs to numbers
        let numeric_file_ids: Vec<f64> = file_ids.iter().map(|id| js::parse_int_10(id)).collect();

        // Get the file records to get the file paths
        let file_records = self.query_file_records_by_ids(&numeric_file_ids).await?;

        if file_records.is_empty() {
            LOG.warn("No files found for the given IDs");
            return Ok(());
        }

        // Delete the records from the database first (cascades to game and player records)
        self.delete_file_records_from_database(&numeric_file_ids).await?;

        // Delete files from the filesystem
        self.delete_files_from_filesystem(&file_records).await;

        let total_duration = ms_since(delete_start_time);
        LOG.info(format!("Deleted {} replay(s) in {total_duration}ms total", file_records.len()));
        Ok(())
    }

    async fn map_game_and_file_records_to_file_result(&self, records: Vec<GameAndFileRecord>) -> Result<Vec<FileResult>, ProviderError> {
        let game_ids: Vec<i64> = records.iter().map(|game| game._id).collect();
        let player_map = self.call(move |db| PlayerRepository::find_all_players_by_game(db, &game_ids)).await?;
        Ok(records
            .iter()
            .map(|game_record| {
                let players = player_map.get(&game_record._id).map(Vec::as_slice).unwrap_or(&[]);
                map_game_record_to_file_result(game_record, players)
            })
            .collect())
    }

    /// Query file records by IDs with automatic chunking to stay under SQLite parameter limits.
    async fn query_file_records_by_ids(&self, file_ids: &[f64]) -> Result<Vec<FileRecord>, ProviderError> {
        let query_start_time = Instant::now();
        let chunked_file_ids = chunk(file_ids, SQLITE_PARAM_LIMIT_BATCH_SIZE);
        let mut file_records: Vec<FileRecord> = Vec::new();

        for batch in chunked_file_ids {
            let batch_records = self
                .call(move |db| {
                    let marks = vec!["?"; batch.len()].join(", ");
                    let statement = Statement::new(
                        format!("select * from \"file\" where \"file\".\"_id\" in ({marks})"),
                        batch.iter().map(|id| Param::number(*id)).collect(),
                    );
                    sqlite::all(db, &statement, |columns, row| {
                        Ok(FileRecord {
                            _id: columns.integer(row, "_id")?,
                            folder: columns.text(row, "folder")?,
                            name: columns.text(row, "name")?,
                            size_bytes: columns.integer(row, "size_bytes")?,
                            birth_time: columns.text_or_null(row, "birth_time")?,
                        })
                    })
                })
                .await?;
            file_records.extend(batch_records);
        }

        let query_duration = ms_since(query_start_time);
        LOG.info(format!("File record query completed in {query_duration}ms (found {} records)", file_records.len()));

        Ok(file_records)
    }

    /// Delete file records from database by IDs with automatic chunking.
    /// Cascades to game and player records.
    async fn delete_file_records_from_database(&self, file_ids: &[f64]) -> Result<(), ProviderError> {
        let db_delete_start_time = Instant::now();
        let chunked_delete_ids = chunk(file_ids, SQLITE_PARAM_LIMIT_BATCH_SIZE);

        for batch in chunked_delete_ids {
            // (`FileRepository.deleteFileById(db, ...batch)`, with ids as JavaScript has them: text
            // that is no number is NaN, which SQLite takes as NULL.)
            self.call(move |db| {
                let marks = vec!["?"; batch.len()].join(", ");
                let statement = Statement::new(
                    format!("delete from \"file\" where \"_id\" in ({marks})"),
                    batch.iter().map(|id| Param::number(*id)).collect(),
                );
                sqlite::run(db, &statement)
            })
            .await?;
        }

        let db_delete_duration = ms_since(db_delete_start_time);
        LOG.info(format!("Database delete completed in {db_delete_duration}ms (deleted {} records)", file_ids.len()));
        Ok(())
    }

    /// Delete files from filesystem by moving them to trash.
    /// Returns the number of files that failed to delete.
    async fn delete_files_from_filesystem(&self, file_records: &[FileRecord]) -> usize {
        let fs_delete_start_time = Instant::now();
        let file_paths = file_records.iter().map(|record| node_path::resolve(&[&record.folder, &record.name]));
        let delete_promises = futures::future::join_all(file_paths.map(|file_path| (self.inner.trash_item)(file_path))).await;
        let err_count = delete_promises.iter().filter(|settled| settled.is_err()).count();
        let fs_delete_duration = ms_since(fs_delete_start_time);

        if err_count > 0 {
            LOG.warn(format!("{err_count} file(s) failed to delete from filesystem in {fs_delete_duration}ms"));
        } else {
            LOG.info(format!("Filesystem delete completed in {fs_delete_duration}ms"));
        }

        err_count
    }

    /// Indexes `folder` and the folders under it (SUBFOLDER_DEPTH deep, MAX_FOLDERS at most), and
    /// forgets the files of folders under it that are gone from disk.
    async fn sync_folder_tree(&self, folder: &str, on_progress: Option<OnProgress>, request_id: Option<u64>) -> Result<(), ProviderError> {
        let root = folder.to_string();
        let folders = blocking(move || {
            let mut folders = vec![root];
            let mut depth = vec![0];
            let mut i = 0;
            while i < folders.len() && folders.len() < MAX_FOLDERS {
                if depth[i] < SUBFOLDER_DEPTH {
                    match read_dir(&folders[i]) {
                        Ok(entries) => {
                            for (name, kind) in entries {
                                if kind == crate::own_replay_folder::Kind::Directory && folders.len() < MAX_FOLDERS {
                                    folders.push(node_path::join(&[&folders[i], &name]));
                                    depth.push(depth[i] + 1);
                                }
                            }
                        }
                        Err(err) => LOG.warn(format!("Could not list {}: Error: {}", folders[i], err.message)),
                    }
                }
                i += 1;
            }
            folders
        })
        .await;
        for f in &folders {
            if self.is_request_superseded(request_id) {
                return Ok(());
            }
            let progress = if f == folder { on_progress.clone() } else { None };
            self.sync_replay_database(f, progress, INSERT_REPLAY_BATCH_SIZE, request_id).await?;
        }
        let listed: HashSet<&String> = folders.iter().collect();
        let root = folder.to_string();
        for gone in self.call(move |db| FileRepository::find_folders_under(db, &root)).await? {
            if !listed.contains(&gone) && !path_exists(&gone).await {
                let folder_gone = gone.clone();
                let files = self.call(move |db| FileRepository::find_all_files_in_folder(db, &folder_gone)).await?;
                let ids: Vec<i64> = files.iter().map(|file| file._id).collect();
                for batch in chunk(&ids, SQLITE_PARAM_LIMIT_BATCH_SIZE) {
                    self.call(move |db| FileRepository::delete_file_by_id(db, &batch)).await?;
                }
                LOG.info(format!("Forgot {} replay(s) of {gone} (no longer on disk)", files.len()));
            }
        }
        Ok(())
    }

    async fn sync_replay_database(
        &self,
        folder: &str,
        on_progress: Option<OnProgress>,
        batch_size: i64,
        request_id: Option<u64>,
    ) -> Result<(), ProviderError> {
        let sync_start_time = Instant::now();

        // Start fetching existing files from database
        let folder_owned = folder.to_string();
        let existing_files_promise = self.call(move |db| FileRepository::find_files_to_sync_in_folder(db, &folder_owned));

        // Use streaming to discover .slp files (non-blocking)
        // This avoids blocking the main thread when scanning large directories
        let folder_owned = folder.to_string();
        let scan = blocking(move || {
            let mut slp_file_names: Vec<String> = Vec::new();
            let mut total_scanned = 0;

            for progress in stream_slp_files(&folder_owned, 200) {
                total_scanned = progress.scanned;

                // Log intermediate progress for large directories
                if !progress.complete && total_scanned % 1000 == 0 {
                    LOG.info(format!("Scanned {total_scanned} entries, found {} .slp files so far...", progress.slp_files.len()));
                }
                slp_file_names = progress.slp_files;
            }
            (slp_file_names, total_scanned)
        });

        // Wait for existing files query to complete
        let (existing_files, (slp_file_names, total_scanned)) = tokio::join!(existing_files_promise, scan);
        let existing_files = existing_files?;

        let req_log = match request_id {
            Some(id) if id != 0 => format!("[Request {id}] "),
            _ => String::new(),
        };
        LOG.info(format!(
            "{req_log}Found {} .slp files on disk (scanned {total_scanned} entries), {} files in database",
            slp_file_names.len(),
            existing_files.len()
        ));

        // Run delete and insert sequentially for better performance
        // SQLite is single-writer, so running these in parallel just adds overhead
        // and lock contention without any benefit

        // Find all records in the database that no longer exist
        let delete_old_replays = async {
            let delete_start_time = Instant::now();
            let set_of_slp_file_names: HashSet<&String> = slp_file_names.iter().collect();
            let file_ids_to_delete: Vec<i64> =
                existing_files.iter().filter(|file| !set_of_slp_file_names.contains(&file.name)).map(|file| file._id).collect();

            if file_ids_to_delete.is_empty() {
                LOG.info("No replays to delete");
                return Ok::<(), DatabaseError>(());
            }

            LOG.info(format!("Deleting {} replays that no longer exist on disk", file_ids_to_delete.len()));
            let chunked_file_ids_to_delete = chunk(&file_ids_to_delete, batch_size);
            let mut deleted_count = 0;

            for batch in chunked_file_ids_to_delete {
                let batch_start_time = Instant::now();
                let batch_length = batch.len();
                self.call(move |db| FileRepository::delete_file_by_id(db, &batch)).await?;
                deleted_count += batch_length;
                let batch_duration = ms_since(batch_start_time);
                LOG.info(format!(
                    "Deleted batch of {batch_length} replays in {batch_duration}ms ({deleted_count}/{})",
                    file_ids_to_delete.len()
                ));
            }

            let delete_duration = ms_since(delete_start_time);
            LOG.info(format!("Completed deleting {} replays in {delete_duration}ms", file_ids_to_delete.len()));
            Ok(())
        };
        if let Err(err) = delete_old_replays.await {
            LOG.warn(format!("Error removing deleted replays: {err}"));
        }

        // A replay indexed while Dolphin was still writing it (its header not written yet, or no end yet: a sync
        // as the game starts) is indexed again once its size changed. Indexed once otherwise, it kept no match id and
        // the match history never found it (bug report #854: two games of a 2v2 set).
        let mut changed = self.changed_unfinished_files(folder, &existing_files, &slp_file_names).await;
        if !changed.is_empty() {
            LOG.info(format!("Indexing {} replay(s) again: written since they were indexed unfinished", changed.len()));
            let ids = changed.clone();
            if let Err(err) = self.call(move |db| FileRepository::delete_file_by_id(db, &ids)).await {
                LOG.warn(format!("Error removing replays to index again: {err}"));
                changed.clear();
            }
        }
        let existing_files: Vec<ppo_database::repositories::FileIdAndName> = existing_files
            .into_iter()
            .filter(|file| !changed.contains(&file._id))
            .map(|file| ppo_database::repositories::FileIdAndName { _id: file._id, name: file.name })
            .collect();

        if let Err(err) = self.insert_new_replays(folder, &slp_file_names, &existing_files, on_progress, batch_size, request_id).await {
            return Err(ProviderError::error(format!("Error inserting new replays: {err}")));
        }

        let sync_duration = ms_since(sync_start_time);
        LOG.info(format!("Total sync operation completed in {sync_duration}ms"));
        Ok(())
    }

    /// The ids of the files of `folder` indexed unfinished ([`FileToSync::unfinished`]) whose size on disk is no longer
    /// the size they were indexed at. (Only those are looked at: a few crashed games and the game being played.)
    async fn changed_unfinished_files(&self, folder: &str, files: &[FileToSync], on_disk: &[String]) -> Vec<i64> {
        let on_disk: HashSet<&String> = on_disk.iter().collect();
        let unfinished: Vec<(i64, String, i64)> = files
            .iter()
            .filter(|file| file.unfinished && on_disk.contains(&file.name))
            .map(|file| (file._id, node_path::join(&[folder, &file.name]), file.size_bytes))
            .collect();
        if unfinished.is_empty() {
            return Vec::new();
        }
        blocking(move || {
            unfinished
                .into_iter()
                .filter(|(_, path, size_bytes)| {
                    ppo_common::fs_stat::metadata(path).is_ok_and(|info| info.len() as i64 != *size_bytes)
                })
                .map(|(id, _, _)| id)
                .collect()
        })
        .await
    }

    /// Find all new SLP files that are not yet in the database
    async fn insert_new_replays(
        &self,
        folder: &str,
        slp_file_names: &[String],
        existing_files: &[ppo_database::repositories::FileIdAndName],
        on_progress: Option<OnProgress>,
        batch_size: i64,
        request_id: Option<u64>,
    ) -> Result<(), ProviderError> {
        let insert_start_time = Instant::now();
        let set_of_existing_replay_names: HashSet<&String> = existing_files.iter().map(|r| &r.name).collect();
        let slp_files_to_add: Vec<String> =
            slp_file_names.iter().filter(|name| !set_of_existing_replay_names.contains(name)).cloned().collect();
        let total = slp_files_to_add.len();
        let progress = |current: usize| {
            if let Some(on_progress) = &on_progress {
                on_progress(Progress { current: current as i64, total: total as i64 });
            }
        };

        if total == 0 {
            LOG.info("No new replays to add");
            return Ok(());
        }

        LOG.info(format!("Adding {total} new replays to database"));
        let mut replays_added = 0;
        let chunked_replays = chunk(&slp_files_to_add, batch_size);

        // Process each batch in a single transaction for optimal performance
        // This reduces transaction overhead from N transactions to 1 per batch
        for batch in chunked_replays {
            if self.is_request_superseded(request_id) {
                progress(replays_added);
                return Ok(());
            }

            let batch_start_time = Instant::now();

            // Parse files using managed worker pool (if available) before transaction
            // Pool is created on-demand and will auto-shutdown after idle timeout
            // This allows parallel parsing off the main thread across multiple workers
            let mut parsed_files: HashMap<String, ParsedFileInfo> = HashMap::new();
            if let Some(worker_pool) = &self.inner.worker_pool {
                let parse_start_time = Instant::now();
                let parse_results = worker_pool.parse_replay_file_batch(folder, &batch).await.map_err(js_error)?;
                let parse_duration = ms_since(parse_start_time);
                let files_per_second = files_per_sec(batch.len(), parse_duration);
                let pool_size = worker_pool.get_pool_size();
                let pool_info = if pool_size > 0 { format!(" across {pool_size} workers") } else { String::new() };
                LOG.info(format!(
                    "Worker pool parsed {} files in {parse_duration}ms ({files_per_second} files/sec{pool_info})",
                    batch.len()
                ));

                let first_failure = parse_results.iter().find(|r| !r.success).and_then(|r| r.error.clone());
                let parse_failures = parse_results.iter().filter(|r| !r.success).count();
                for result in parse_results {
                    if let (true, Some(data)) = (result.success, result.data) {
                        parsed_files.insert(result.filename, data);
                    }
                }
                if parse_failures > 0 {
                    LOG.warn(format!("Failed to parse {parse_failures} replay(s):  {}", first_failure.unwrap_or_default()));
                }
            }

            // Insert parsed files into database within a transaction
            let (this, folder_owned, batch_owned) = (self.clone(), folder.to_string(), batch.clone());
            let runtime = tokio::runtime::Handle::current();
            let batch_results: Vec<Result<(), String>> = self
                .call(move |db| {
                    transaction(db, |trx| {
                        let mut results = Vec::new();

                        // Process files sequentially within the transaction
                        // SQLite is single-writer, so parallel processing just creates lock contention
                        for filename in &batch_owned {
                            if this.is_request_superseded(request_id) {
                                break;
                            }

                            // Use pre-parsed data if available, otherwise parse on demand
                            let inserted = match parsed_files.remove(filename) {
                                Some(parsed_info) => Ok(parsed_info),
                                None => this.parse_replay_file(&runtime, &folder_owned, filename).map_err(InsertError::Other),
                            }
                            .and_then(|parsed_info| {
                                let file_record = insert_file(trx, generate_new_file(&folder_owned, &parsed_info))?;

                                let new_game = generate_new_game(&file_record, &parsed_info, &this.inner.tz).map_err(InsertError::Other)?;
                                let game_record = insert_game(trx, new_game)?;
                                let new_players = generate_new_players(game_record._id, &parsed_info);
                                insert_player(trx, &new_players)?;
                                Ok(())
                            });
                            results.push(inserted.map_err(InsertError::batch_text));
                        }

                        Ok(results)
                    })
                })
                .await?;

            let successful = batch_results.iter().filter(|r| r.is_ok()).count();
            let failed: Vec<&String> = batch_results.iter().filter_map(|r| r.as_ref().err()).collect();

            replays_added += successful;
            let batch_duration = ms_since(batch_start_time);
            let files_per_second = files_per_sec(successful, batch_duration);
            LOG.info(format!("Added {replays_added}/{total} replays in {batch_duration}ms ({files_per_second} files/sec)"));

            if !failed.is_empty() {
                LOG.warn(format!("Failed to add {} replay(s):  {}", failed.len(), failed[0]));
            }

            progress(replays_added);
        }

        let insert_duration = ms_since(insert_start_time);
        let total_files_per_sec = files_per_sec(replays_added, insert_duration);
        LOG.info(format!("Completed adding {replays_added} replays in {insert_duration}ms (avg {total_files_per_sec} files/sec)"));

        progress(total);
        Ok(())
    }

    /// Parse a replay file using the managed worker pool if available, otherwise fallback to
    /// parsing on the calling thread. The pool will be created on-demand and automatically shut
    /// down after idle timeout.
    ///
    /// (Called on the database's thread, inside a transaction, which holds the only connection while
    /// it waits.)
    fn parse_replay_file(&self, runtime: &tokio::runtime::Handle, folder: &str, filename: &str) -> Result<ParsedFileInfo, ProviderError> {
        if let Some(worker_pool) = &self.inner.worker_pool {
            let result = runtime.block_on(worker_pool.parse_replay_file(folder, filename)).map_err(js_error)?;
            match (result.success, result.data) {
                (true, Some(data)) => Ok(data),
                _ => Err(ProviderError::error(format!(
                    "Failed to parse replay file {filename}: {}",
                    result.error.as_deref().unwrap_or("undefined")
                ))),
            }
        } else {
            // Fallback to main thread parsing
            Ok(read_replay_file_info(folder, filename))
        }
    }

    /// Insert a new replay file (creates its own transaction).
    /// This method is used for single-file operations like loading a file that isn't in the database.
    async fn insert_new_replay_file(&self, folder: &str, filename: &str) -> Result<InsertedReplay, ProviderError> {
        let (this, folder, filename) = (self.clone(), folder.to_string(), filename.to_string());
        let runtime = tokio::runtime::Handle::current();
        // (An error of the provider's own leaves the transaction as the database's would: rolled back.)
        let failure: Arc<Mutex<Option<ProviderError>>> = Arc::new(Mutex::new(None));
        let failed = failure.clone();
        let inserted = self
            .call(move |db| {
                transaction(db, |trx| {
                    let work = || -> Result<InsertedReplay, InsertError> {
                        let parsed_info = this.parse_replay_file(&runtime, &folder, &filename).map_err(InsertError::Other)?;
                        let file_record = insert_file(trx, generate_new_file(&folder, &parsed_info))?;

                        let new_game = generate_new_game(&file_record, &parsed_info, &this.inner.tz).map_err(InsertError::Other)?;
                        let game_record = insert_game(trx, new_game)?;
                        let new_players = generate_new_players(game_record._id, &parsed_info);
                        // A replay listed by name and date only has no players (an insert of none is an SQL error).
                        let player_records = if new_players.is_empty() { Vec::new() } else { insert_player(trx, &new_players)? };

                        Ok(InsertedReplay { file_record, game_record: Some(game_record), player_records })
                    };
                    work().map_err(|err| match err {
                        InsertError::Database(err) => err,
                        InsertError::Other(err) => {
                            *failed.lock().unwrap() = Some(err);
                            DatabaseError::error("the transaction's work failed")
                        }
                    })
                })
            })
            .await;
        let own_failure = failure.lock().unwrap().take();
        match (inserted, own_failure) {
            (_, Some(err)) => Err(err),
            (inserted, None) => Ok(inserted?),
        }
    }
}

/// An error that came as its text (`String(err)`: "Error: ...").
fn js_error(text: String) -> ProviderError {
    match text.strip_prefix("Error: ") {
        Some(message) => ProviderError::error(message),
        None => ProviderError::Js { name: "", message: text },
    }
}

fn text(value: &str) -> Option<Param> {
    Some(Param::text(value))
}

fn integer(value: i64) -> Option<Param> {
    Some(Param::Integer(value))
}

fn generate_new_file(folder: &str, parsed_info: &ParsedFileInfo) -> Row {
    vec![
        ("name", text(&parsed_info.filename)),
        ("folder", text(folder)),
        ("size_bytes", Some(Param::number(parsed_info.size_bytes as f64))),
        ("birth_time", parsed_info.birth_time.as_deref().map(Param::text)),
    ]
}

fn generate_new_game(file: &FileRecord, parsed_info: &ParsedFileInfo, tz: &Tz) -> Result<Row, ProviderError> {
    let now = ppo_common::js::date_now();
    // Load settings
    let settings = match &parsed_info.settings {
        Some(settings) if !settings.players.is_empty() => settings,
        _ => {
            // Our replay format has no parser yet (replay_format.rs): list the file with
            // only its date, so the browser shows it instead of skipping it.
            let start_time = infer_start_time_in(None, &file.name, file.birth_time.as_deref(), tz, now)?;
            return Ok(vec![
                ("file_id", integer(file._id)),
                ("is_ranked", bool_to_int(Some(false)).map(Param::Integer)),
                ("is_teams", bool_to_int(Some(false)).map(Param::Integer)),
                ("stage", Some(Param::Null)),
                ("start_time", Some(start_time.into())),
                ("platform", Some(Param::Null)),
                ("console_nickname", Some(Param::Null)),
                ("mode", Some(Param::Null)),
                ("last_frame", Some(Param::Null)),
                ("timer_type", Some(Param::Null)),
                ("starting_timer_secs", Some(Param::Null)),
                ("session_id", Some(Param::Null)),
            ]);
        }
    };
    let metadata = parsed_info.metadata.as_ref();

    let session_id = settings.match_info.session_id.clone();
    let is_ranked = session_id.as_deref().is_some_and(|id| id.starts_with("mode.ranked-"));

    let game_start_time =
        infer_start_time_in(metadata.and_then(|m| m.start_at.as_deref()), &file.name, file.birth_time.as_deref(), tz, now)?;

    Ok(vec![
        ("file_id", integer(file._id)),
        ("is_ranked", bool_to_int(Some(is_ranked)).map(Param::Integer)),
        ("is_teams", bool_to_int(Some(settings.is_teams)).map(Param::Integer)),
        ("stage", settings.stage_id.map(Param::Integer)),
        ("start_time", Some(game_start_time.into())),
        ("platform", metadata.map(|m| Param::text(m.played_on.as_str()))),
        // (A `.brep`'s metadata has no console nickname.)
        ("console_nickname", None),
        ("mode", integer(settings.game_mode)),
        ("last_frame", metadata.and_then(|m| m.last_frame).map(Param::Integer)),
        ("timer_type", settings.timer_type.map(Param::Integer)),
        ("starting_timer_secs", settings.starting_timer_seconds.map(Param::Integer)),
        ("session_id", Some(session_id.into())),
        ("game_number", integer(settings.match_info.game_number)),
        ("tiebreak_number", integer(settings.match_info.tiebreaker_number)),
        ("pplus_release", Some(parsed_info.pplus_release.clone().flatten().into())),
        ("game_build", Some(parsed_info.game_build.clone().flatten().into())),
    ])
}

fn generate_new_players(game_id: i64, parsed_info: &ParsedFileInfo) -> Vec<Row> {
    let settings = match &parsed_info.settings {
        Some(settings) if !settings.players.is_empty() => settings,
        _ => return Vec::new(),
    };

    let winner_indices = &parsed_info.winner_indices;
    settings
        .players
        .iter()
        .map(|player| {
            let is_winner = winner_indices.contains(&player.player_index);
            // (A `.brep`'s metadata has no names: they are the settings'.)
            let names = extract_player_names(player.player_index, settings, None);
            vec![
                ("game_id", integer(game_id)),
                ("port", integer(player.player_index + 1)),
                ("type", integer(player.kind)),
                ("character_id", integer(player.character_id)),
                ("character_color", integer(player.character_color)),
                ("team_id", if settings.is_teams { player.team_id.map(Param::Integer) } else { None }),
                ("is_winner", Some(bool_to_int_or_null(Some(is_winner)).into())),
                ("start_stocks", player.start_stocks.map(Param::Integer)),
                ("connect_code", text(&names.code)),
                ("display_name", text(&names.name)),
                ("tag", text(&names.tag)),
                ("user_id", text(&player.user_id)),
            ]
        })
        .collect()
}

/// A replay's ENDG as the match history counts it (GameEnding).
pub fn game_ending_of(end: Option<&ReplayEnd>) -> GameEnding {
    let Some(end) = end else {
        return GameEnding::Unfinished;
    };
    if end.winner_port.is_some() {
        return GameEnding::Won;
    }
    if end.draw {
        return GameEnding::Draw;
    }
    match end.end_method.as_str() {
        "quit" | "quit-left" | "runback" => GameEnding::Quit,
        "desync" => GameEnding::Desync,
        _ => GameEnding::Unfinished,
    }
}
