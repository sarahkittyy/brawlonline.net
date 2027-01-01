//! The replay database and its provider, the highlights and clips, and the module's endpoints.

use std::fmt::Display;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_core::Scope;
use ppo_database::repositories::{Direction, OrderField};
use ppo_database::{create_database, Database, DatabaseError};
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{Map, Value};

use crate::database_replay_provider::{
    sqlite_real_text, ContinuationArg, DatabaseReplayProvider, FiltersArg, FolderArg, LimitArg, MatchIdArg, OnProgress, OrderArg,
    OrderFieldArg, ProviderError, SearchArgs, TrashItem,
};
use crate::highlights::detect_highlights::DETECTOR_VERSION;
use crate::highlights::types::ReplayHighlights;
use crate::payload;
use ppo_common::js_value::JsValue;
use ppo_database::filters::types::ReplayFilter;
use crate::folder_tree_service::FolderTreeService;
use crate::highlights::all_highlights::AllHighlights;
use crate::highlights::highlight_service::{DatabasePromise, HighlightService, HighlightSettings};
use crate::highlights::manual_clips::{ManualClips, ManualClipsDeps, SavedClip, Watching};
use crate::highlights::string_search::HighlightStrings;
use crate::highlights::strings::StringSearch;
use crate::highlights::replay_marks::{request_marks, without_removed_clips, PlaybackMark};
use crate::highlights::types::ManualClip;
use crate::ipc::*;
use ppo_common::node_path;
use crate::rebase_replay_paths::{rebase_replay_paths, FolderMove};
use crate::replay_format::is_replay_file_name;
use crate::replay_indexing_pool::{create_managed_replay_indexing_pool, ReplayIndexingPoolManager};
use crate::types::Progress;

/// The log, without a scope.
const LOG: Scope = Scope::new("");

const REPLAY_DATABASE_NAME: &str = "replays.sqlite";

/// What [`setup`] takes from the rest of the app: its folders and locale, the shell's bin, the
/// settings manager and the Dolphin manager.
pub struct ReplaysSetup {
    /// The user data folder: the replay database is its `replays.sqlite`.
    pub user_data: String,
    /// The app's locale. Not used for the order of folder names: `localeCompare` without a locale
    /// is V8's default locale, which is the system's, not the app's (an app started with
    /// `--lang=sv` on an en-US Windows has the locale "sv" and `new Intl.Collator()` "en-US"); that
    /// is `ppo_database::collation::default_locale()`.
    pub locale: String,
    /// `process.env.NODE_ENV === "development"`: the database is in memory.
    pub is_development: bool,
    /// The folder `createDatabase` says it runs the migrations in (its log line only).
    pub migrations_folder: PathBuf,
    /// `shell.trashItem(path)`.
    pub trash_item: TrashItem,
    /// `settingsManager.get().settings`: `{ detectHighlights: !disableHighlightDetection, clipOnLrz,
    /// clipHotkeys: clipHotkeys ?? [] }`.
    pub highlight_settings: Arc<dyn Fn() -> HighlightSettings + Send + Sync>,
    /// `settingsManager.get().settings`: `[rootSlpPath, ...extraSlpPaths]`.
    pub replay_folders: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    /// `settingsManager.get().settings.manualClips`.
    pub manual_clips: Arc<dyn Fn() -> Vec<ManualClip> + Send + Sync>,
    /// `settingsManager.updateSetting("manualClips", clips)`; what it fails with is `String(err)`.
    pub save_manual_clips: Arc<dyn Fn(Vec<ManualClip>) -> BoxFuture<'static, Result<(), String>> + Send + Sync>,
    /// `settingsManager.get().settings.removedHotkeyClips`.
    pub removed_hotkey_clips: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    /// `settingsManager.getRootSlpPath()`.
    pub root_slp_path: Arc<dyn Fn() -> String + Send + Sync>,
    /// `dolphinManager.spectateDir()`.
    pub spectate_dir: Arc<dyn Fn() -> String + Send + Sync>,
    /// `path.join(dolphinManager.netplayOnlineDir(), ROOM_WATCH_FOLDER)`.
    pub room_watch_dir: Arc<dyn Fn() -> String + Send + Sync>,
    /// "Save Spectated Games" (`settingsManager.getSaveSpectatedGames()`).
    pub save_spectated: Arc<dyn Fn() -> bool + Send + Sync>,
}

type Created = Shared<BoxFuture<'static, Result<(Database, DatabaseReplayProvider), DatabaseError>>>;

/// What the Dolphin manager and the app's quit need of the module: the caller hands each on.
#[derive(Clone)]
pub struct Replays {
    created: Created,
    worker_pool_manager: Arc<ReplayIndexingPoolManager>,
    highlight_service: HighlightService,
    manual_clips: Arc<ManualClips>,
    clips: Arc<dyn Fn() -> Vec<ManualClip> + Send + Sync>,
    removed_hotkey_clips: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
}

impl Replays {
    /// `dolphinManager.setReplayPathRebaser(...)`'s function: a replay folder moved into the Brawl
    /// Online folder keeps its indexed games and highlights.
    pub async fn rebase_replay_paths(&self, folder_move: &FolderMove) -> Result<(), DatabaseError> {
        let (database, _) = self.created.clone().await?;
        rebase_replay_paths(&database, folder_move).await
    }

    /// `dolphinManager.events.subscribe(...)`'s work for an event of type PLAYBACK_STATUS: the
    /// status' `savedClips`.
    pub fn on_playback_status(&self, saved_clips: &[SavedClip]) {
        self.manual_clips.on_status(saved_clips);
    }

    /// The same event's spectated game: kept once watched to its end.
    pub fn on_watching(&self, watching: Watching) {
        self.manual_clips.on_watching(watching);
    }

    /// `dolphinManager.replayMarks`: a replay played gets its highlights, hotkey clips and manual
    /// clips (not the removed ones) as stars on the seek bar.
    pub async fn replay_marks(&self, paths: &[String]) -> Vec<PlaybackMark> {
        let service = self.highlight_service.clone();
        let removed: Arc<[String]> = (self.removed_hotkey_clips)().into();
        request_marks(
            paths,
            move |path: String| {
                let (service, removed) = (service.clone(), removed.clone());
                async move { service.get_highlights(&path).await.map(|found| without_removed_clips(&path, found, &removed)) }
            },
            &(self.clips)(),
        )
        .await
    }

    /// `app.on("quit", ...)`: the indexing workers end with the launcher.
    pub async fn quit(&self) {
        LOG.info("App quitting, terminating worker pool...");
        self.worker_pool_manager.terminate().await;
        // The highlights worker's own quit listener (register_worker), registered after setup's.
        self.highlight_service.quit().await;
    }

    /// The module's highlight service (the one the endpoints answer from).
    pub fn highlight_service(&self) -> &HighlightService {
        &self.highlight_service
    }

    /// The replay list's provider, once the database is open.
    pub async fn provider(&self) -> Result<DatabaseReplayProvider, DatabaseError> {
        Ok(self.created.clone().await?.1)
    }

    /// The database the list and the highlights are kept in, once it is open. (The launcher never
    /// closes it; a test does, to remove the folder its file is in.)
    #[doc(hidden)]
    pub async fn database(&self) -> Result<Database, DatabaseError> {
        Ok(self.created.clone().await?.0)
    }
}

/// A rejection as the page's `invoke` has it: the thrown value's `String`.
fn thrown<E: Display + 'static>(err: E) -> IpcError {
    // The database worker's plain object `{ code }` keeps its value for the rejection's log line.
    let any: &dyn std::any::Any = &err;
    let worker = match (any.downcast_ref::<ProviderError>(), any.downcast_ref::<DatabaseError>()) {
        (Some(ProviderError::Database(DatabaseError::Worker(e))), _) | (_, Some(DatabaseError::Worker(e))) => Some(e),
        _ => None,
    };
    if let Some(e) = worker {
        return IpcError::thrown_value(err.to_string(), serde_json::json!({ "code": e.code }));
    }
    let text = err.to_string();
    for name in ["Error", "TypeError", "RangeError", "SqliteError"] {
        if let Some(message) = text.strip_prefix(name).and_then(|rest| rest.strip_prefix(": ")) {
            return IpcError::named(name, message);
        }
    }
    // (What is no Error: the database worker's plain object, "[object Object]".)
    IpcError::named("", text)
}

/// `Promise.all([a, b])`: both run to their ends whatever the other does, and the answer is both
/// values or the first failure.
async fn promise_all<A, B>(
    a: impl Future<Output = IpcResult<A>> + Send + 'static,
    b: impl Future<Output = IpcResult<B>> + Send + 'static,
) -> IpcResult<(A, B)>
where
    A: Send + 'static,
    B: Send + 'static,
{
    async fn settled<T>(task: tokio::task::JoinHandle<IpcResult<T>>) -> IpcResult<T> {
        match task.await {
            Ok(settled) => settled,
            Err(err) => Err(IpcError::new(err.to_string())),
        }
    }
    futures::future::try_join(settled(tokio::spawn(a)), settled(tokio::spawn(b))).await
}

async fn create_replay_provider(
    user_data: String,
    is_development: bool,
    migrations_folder: PathBuf,
    worker_pool_manager: Arc<ReplayIndexingPoolManager>,
    trash_item: TrashItem,
) -> Result<(Database, DatabaseReplayProvider), DatabaseError> {
    let replay_database_folder = node_path::join(&[&user_data, REPLAY_DATABASE_NAME]);
    let database_path = if is_development { None } else { Some(Path::new(&replay_database_folder)) };
    let database = match create_database(database_path, &migrations_folder).await {
        Ok(database) => database,
        Err(err) => {
            LOG.error(format!(
                "Failed to initialize replay database at {replay_database_folder}: {err}. Using in-memory database instead."
            ));
            create_database(None, &migrations_folder).await?
        }
    };
    let provider = DatabaseReplayProvider::new(database.clone(), Some(worker_pool_manager), trash_item);
    Ok((database, provider))
}

/// Registers the endpoints. Called on the async runtime: the database is opened by a task that
/// starts now.
///
/// The caller also has the Dolphin manager follow the room watch's clips, and hands the Dolphin
/// manager and the app's quit what [`Replays`] has.
pub fn setup(registry: &mut Registry, events: Events, deps: ReplaysSetup) -> Replays {
    // Create the managed replay indexing pool (lazy initialization + idle timeout)
    // Workers will be created on-demand and automatically shut down after 5 minutes of inactivity
    setup_with_pool(registry, events, deps, create_managed_replay_indexing_pool())
}

/// [`setup`] with the indexing pool's manager given: for the tests, whose pool is that of a
/// computer with a number of cores of their choice.
#[doc(hidden)]
pub fn setup_with_pool(
    registry: &mut Registry,
    events: Events,
    deps: ReplaysSetup,
    worker_pool_manager: Arc<ReplayIndexingPoolManager>,
) -> Replays {
    let tree_service = FolderTreeService::new(&ppo_database::collation::default_locale());
    LOG.info("Replay indexing pool manager created (workers will be created on-demand)");

    let created: Created =
        create_replay_provider(deps.user_data, deps.is_development, deps.migrations_folder, worker_pool_manager.clone(), deps.trash_item)
            .boxed()
            .shared();
    tokio::spawn(created.clone());

    let database: DatabasePromise = {
        let created = created.clone();
        async move { Ok(created.await?.0) }.boxed().shared()
    };
    let highlight_settings = deps.highlight_settings;
    let settings_of_highlights = highlight_settings.clone();
    let highlight_service = HighlightService::new(database, move || highlight_settings());

    let replay_folders = deps.replay_folders;
    let (folders, to_page) = (replay_folders.clone(), events.clone());
    let strings =
        HighlightStrings::new(highlight_service.clone(), move || folders(), move |progress| to_page.emit(HIGHLIGHT_STRINGS_EVENT, progress));
    let to_page = events.clone();
    let all_highlights =
        Arc::new(AllHighlights::new(highlight_service.clone(), move || replay_folders(), move |event| to_page.emit(ALL_HIGHLIGHTS_EVENT, event)));

    // The playback Dolphin's seek bar clips (Clip, then "Save as highlight"): Replays > Highlights > Manual Clips.
    // Room watch's in the netplay game too (ppo-dolphin-base's room_watch_files.rs), as statuses of its own.
    let (clips, save, spectate_dir, room_watch_dir, replay_dir, save_spectated) =
        (deps.manual_clips.clone(), deps.save_manual_clips, deps.spectate_dir, deps.room_watch_dir, deps.root_slp_path, deps.save_spectated);
    let manual_clips = Arc::new(ManualClips::new(ManualClipsDeps {
        clips: Box::new(move || clips()),
        save: Box::new(move |clips| save(clips)),
        spectate_dir: Box::new(move || spectate_dir()),
        room_watch_dir: Some(Box::new(move || room_watch_dir())),
        replay_dir: Box::new(move || replay_dir()),
        save_spectated: Box::new(move || save_spectated()),
    }));

    let replays = Replays {
        created: created.clone(),
        worker_pool_manager,
        highlight_service: highlight_service.clone(),
        manual_clips,
        clips: deps.manual_clips,
        removed_hotkey_clips: deps.removed_hotkey_clips,
    };
    let replay_provider = move || {
        let created = created.clone();
        async move { created.await.map(|(_, provider)| provider).map_err(thrown) }
    };

    // The handlers take their payload whatever its shape (payload.rs): a structured clone of what
    // the page sent, read as JavaScript reads it; after a handler, the payload's hash fails for a
    // BigInt in it (`payload::hashed`).
    registry.handle_wire(GET_ALL_HIGHLIGHTS, move |raw: Value| {
        let all_highlights = all_highlights.clone();
        async move {
            let payload = payload::of(&raw);
            payload::hashed(&payload, all_highlights.list().await)
        }
    });

    let of_strings = strings.clone();
    registry.handle(FIND_HIGHLIGHT_STRINGS, move |_: Value| {
        let strings = of_strings.clone();
        async move { strings.start().await.map_err(thrown) }
    });
    let of_strings = strings.clone();
    registry.handle(SEARCH_HIGHLIGHT_STRINGS, move |search: StringSearch| {
        let strings = of_strings.clone();
        async move { strings.search(search).await.map_err(thrown) }
    });
    registry.handle(STARRED_HIGHLIGHT_STRINGS, move |payload: StarredStrings| {
        let strings = strings.clone();
        async move { strings.starred(payload.starred).await.map_err(thrown) }
    });

    let service = highlight_service.clone();
    registry.handle_wire(GET_REPLAY_HIGHLIGHTS, move |raw: Value| {
        let (service, settings) = (service.clone(), settings_of_highlights.clone());
        async move {
            let payload = payload::of(&raw);
            let file_path = payload::destructure(&payload, "filePath")?;
            let highlights = match &file_path {
                JsValue::String(file_path) => service.get_highlights(file_path).await.map_err(thrown)?,
                other => {
                    // (`stat` is the first to read the path, after the settings are looked at.)
                    let s = settings();
                    if !s.detect_highlights && !s.clip_on_lrz {
                        ReplayHighlights::empty(DETECTOR_VERSION)
                    } else {
                        return Err(payload::invalid_arg_type("path", "string or an instance of Buffer or URL", other));
                    }
                }
            };
            payload::hashed(&payload, highlights)
        }
    });

    let tree = tree_service.clone();
    registry.handle_wire(INITIALIZE_FOLDER_TREE, move |raw: Value| {
        let tree = tree.clone();
        async move {
            let payload = payload::of(&raw);
            let folders = payload::destructure(&payload, "folders")?;
            // `rootFolders.map((fullPath) => path.basename(fullPath) ...)`
            let folders: Vec<String> = match &folders {
                JsValue::Array(items) => {
                    let mut texts = Vec::with_capacity(items.len());
                    for item in items {
                        texts.push(payload::path_text("path", item)?.to_string());
                    }
                    texts
                }
                nullish @ (JsValue::Undefined | JsValue::Null) => return Err(payload::read(nullish, "map").unwrap_err()),
                _ => return Err(payload::thrown("TypeError: e.map is not a function")),
            };
            payload::hashed(&payload, tree.init(&folders))
        }
    });

    registry.handle_wire(SELECT_TREE_FOLDER, move |raw: Value| {
        let tree = tree_service.clone();
        async move {
            let payload = payload::of(&raw);
            let folder_path = payload::destructure(&payload, "folderPath")?;
            let answer = match &folder_path {
                JsValue::String(folder_path) => tree.select(folder_path).await.map_err(thrown)?,
                // `nodes.find(({ fullPath }) => fullPath === folder || isSubdirectory(fullPath, folder))`:
                // isSubdirectory's `path.relative` refuses it, unless there is no node to look at.
                other if tree.is_empty() => return Err(IpcError::new(format!("Could not find folder {}", payload::string_of(other)))),
                other => return Err(payload::invalid_arg_type("to", "string", other)),
            };
            payload::hashed(&payload, answer)
        }
    });

    let (provider, service) = (replay_provider.clone(), highlight_service);
    registry.handle_wire(CALCULATE_GAME_STATS, move |raw: Value| {
        let (provider, service) = (provider.clone(), service.clone());
        async move {
            let payload = payload::of(&raw);
            let file_path = payload::destructure(&payload, "filePath")?;
            let replay_provider = provider().await?;
            // (`isReplayFileName(filePath)`'s `path.extname` reads it first.)
            let file_path = payload::path_text("path", &file_path)?.to_string();
            // Ours (.brep) from the recorded fighter memory, in the highlights' worker (stats/brawl_stats.rs).
            let (stats_provider, stats_path) = (replay_provider.clone(), file_path.clone());
            let stats = async move {
                if is_replay_file_name(&stats_path) {
                    service.get_stats(&stats_path).await.map_err(thrown)
                } else {
                    // (It has no stats of a file that is not ours: this is its rejection.)
                    match stats_provider.calculate_game_stats(&stats_path).await {
                        Err(err) => Err(thrown(err)),
                        Ok(_) => Err(IpcError::new(crate::types::STATS_NOT_AVAILABLE)),
                    }
                }
            };
            let file = async move { replay_provider.load_file(&file_path).await.map_err(thrown) };
            let (stats, file) = promise_all(stats, file).await?;
            payload::hashed(&payload, GameStats { file, stats })
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(CALCULATE_STADIUM_STATS, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let payload = payload::of(&raw);
            let file_path = payload::destructure(&payload, "filePath")?;
            let replay_provider = provider().await?;
            // (`loadFile`'s `path.basename` refuses what is no text.)
            let file_path = payload::path_text("path", &file_path)?.to_string();
            let (stats_provider, stats_path) = (replay_provider.clone(), file_path.clone());
            let stadium_stats = async move { stats_provider.calculate_stadium_stats(&stats_path).await.map_err(thrown) };
            let file = async move { replay_provider.load_file(&file_path).await.map_err(thrown) };
            let (stadium_stats, file) = promise_all(stadium_stats, file).await?;
            payload::hashed(&payload, StadiumStats { file, stadium_stats })
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(SEARCH_GAMES, move |raw: Value| {
        let (provider, events) = (provider.clone(), events.clone());
        async move {
            let options = payload::of(&raw);
            let replay_provider = provider().await?;
            // `const { limit = 20, continuation, orderBy = { ... }, filters } = options`
            let limit = payload::read(&options, "limit")?;
            let continuation = payload::prop(&options, "continuation");
            let order_by = payload::prop(&options, "orderBy");
            let filters = payload::prop(&options, "filters");

            // Progress callback for database sync
            let on_progress: OnProgress = Arc::new(move |progress: Progress| events.emit(LOAD_PROGRESS_UPDATED_EVENT, progress));

            let args = SearchArgs {
                folder: folder_arg(&payload::prop(&options, "folderPath")),
                limit: limit_arg(&limit),
                continuation: continuation_arg(&continuation),
                order: order_arg(&order_by),
                filters: filters_arg(&filters),
            };
            let found = replay_provider.search_replays_js(args, Some(on_progress)).await.map_err(thrown)?;
            payload::hashed(&options, found)
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(SEARCH_PLAYERS, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let payload = payload::of(&raw);
            let query = payload::destructure(&payload, "query")?;
            let limit = payload::prop(&payload, "limit");
            let replay_provider = provider().await?;
            // `Math.min(Math.max(limit, 1), 20)`
            let limit = payload::to_number(&limit)?;
            let limit = if limit.is_nan() { f64::NAN } else { limit.max(1.0).min(20.0) };
            // (`query.trim()`.)
            let query = match &query {
                JsValue::String(query) => query.clone(),
                nullish @ (JsValue::Undefined | JsValue::Null) => return Err(payload::read(nullish, "trim").unwrap_err()),
                _ => return Err(payload::thrown("TypeError: e.trim is not a function")),
            };
            let players = replay_provider.search_players(&query, limit).await.map_err(thrown)?;
            payload::hashed(&payload, players)
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(LIST_GAMES, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let payload = payload::of(&raw);
            let filters = filters_arg(&payload::prop(&payload, "filters")).map_err(thrown)?;
            let limit = payload::to_number(&payload::prop(&payload, "limit"))?;
            let limit = if limit.is_finite() && limit >= 1.0 { limit as usize } else { 200 };
            let replay_provider = provider().await?;
            let games = replay_provider.list_games(filters, limit).await.map_err(thrown)?;
            payload::hashed(&payload, games)
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(GET_ALL_FILE_PATHS, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let options = payload::of(&raw);
            let replay_provider = provider().await?;
            // `const { orderBy = { ... }, filters } = options`
            let order_by = payload::read(&options, "orderBy")?;
            let filters = payload::prop(&options, "filters");
            let paths = replay_provider
                .get_all_file_paths_js(folder_arg(&payload::prop(&options, "folderPath")), order_arg(&order_by), filters_arg(&filters))
                .await
                .map_err(thrown)?;
            payload::hashed(&options, paths)
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(REPLAY_VERSION_COUNTS, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let payload = payload::of(&raw);
            let counts = provider().await?.version_counts().await.map_err(thrown)?;
            payload::hashed(&payload, counts)
        }
    });

    let provider = replay_provider.clone();
    registry.handle_wire(DELETE_REPLAYS, move |raw: Value| {
        let provider = provider.clone();
        async move {
            let payload = payload::of(&raw);
            let file_ids = payload::destructure(&payload, "fileIds")?;
            let replay_provider = provider().await?;
            // `log.info(`Deleting ${fileIds.length} replay(s) by ID`)`, then `fileIds.map((id) => parseInt(id, 10))`.
            let file_ids: Vec<String> = match &file_ids {
                JsValue::Array(items) => items.iter().map(payload::string_of).collect(),
                nullish @ (JsValue::Undefined | JsValue::Null) => return Err(payload::read(nullish, "length").unwrap_err()),
                other => {
                    let length = match other {
                        JsValue::String(text) => ppo_common::js::length(text).to_string(),
                        _ => "undefined".to_string(),
                    };
                    LOG.info(format!("Deleting {length} replay(s) by ID"));
                    return Err(payload::thrown("TypeError: e.map is not a function"));
                }
            };
            replay_provider.delete_replays(&file_ids).await.map_err(thrown)?;
            payload::hashed(&payload, Success::OK)
        }
    });

    registry.handle_wire(FIND_REPLAYS_FOR_MATCHES, move |raw: Value| {
        let provider = replay_provider.clone();
        async move {
            let payload = payload::of(&raw);
            let match_ids = payload::destructure(&payload, "matchIds")?;
            let folders = payload::prop(&payload, "folders");
            let replay_provider = provider().await?;
            // `for (const folder of folders.slice(0, 16))`, then `for (const matchId of matchIds.slice(0, 200))`.
            let folders: Vec<Option<String>> = sliced(&folders, 16, "t")?
                .into_iter()
                .map(|folder| match folder {
                    JsValue::String(text) => Some(text),
                    _ => None,
                })
                .collect();
            // (The match ids are read after the folders were indexed: their errors come then.)
            let match_ids: Result<Vec<MatchIdArg>, IpcError> = sliced(&match_ids, 200, "e").map(|ids| ids.iter().map(match_id_arg).collect());
            let found = match match_ids {
                Ok(match_ids) => replay_provider.find_replays_for_matches_js(&match_ids, &folders).await.map_err(thrown)?,
                Err(err) => {
                    replay_provider.find_replays_for_matches_js(&[], &folders).await.map_err(thrown)?;
                    return Err(err);
                }
            };
            let mut answer = Map::new();
            for (match_id, replays) in found {
                answer.insert(match_id, serde_json::to_value(replays)?);
            }
            payload::hashed(&payload, Value::Object(answer))
        }
    });
    replays
}

/// A payload's `folderPath` as `searchReplays` and `getAllFilePaths` take it.
fn folder_arg(v: &JsValue) -> FolderArg {
    match v {
        JsValue::Undefined => FolderArg::Undefined,
        JsValue::Null => FolderArg::Null,
        JsValue::String(text) => FolderArg::Text(text.clone()),
        other => FolderArg::Other(payload::string_of(other)),
    }
}

/// `limit = 20`, and what `limit + 1` makes of it.
fn limit_arg(v: &JsValue) -> LimitArg {
    match v {
        JsValue::Undefined => LimitArg::Number(20.0),
        JsValue::Null => LimitArg::Number(0.0),
        JsValue::Bool(b) => LimitArg::Number(f64::from(u8::from(*b))),
        JsValue::Number(n) => LimitArg::Number(*n),
        other if payload::is_bigint(other) => LimitArg::BigInt,
        // `limit + 1` takes a Boolean, Number, String or BigInt object's primitive.
        other => match ppo_common::js_payload::wrapped(other) {
            Some(primitive) => limit_arg(&primitive),
            None => LimitArg::Text(payload::string_of(other)),
        },
    }
}

/// `Continuation.fromString(continuation)`'s first steps: no token for a falsy value, else
/// `Buffer.from(continuation, "base64")`.
fn continuation_arg(v: &JsValue) -> ContinuationArg {
    if payload::falsy(v) {
        return ContinuationArg::None;
    }
    match v {
        JsValue::String(text) => ContinuationArg::Text(text.clone()),
        other => match payload::buffer_from_base64(other) {
            Ok(bytes) => ContinuationArg::Bytes(bytes),
            Err(err) => ContinuationArg::Refused(ProviderError::Js { name: "", message: err.message }),
        },
    }
}

/// `orderBy = { field: "startTime", direction: "desc" }`, read as the provider and kysely read it.
fn order_arg(v: &JsValue) -> OrderArg {
    match v {
        JsValue::Undefined => OrderArg::of((OrderField::StartTime, Some(Direction::Desc))),
        JsValue::Null => OrderArg {
            field: None,
            direction: Err(ProviderError::Js { name: "TypeError", message: "Cannot read properties of null (reading 'direction')".into() }),
        },
        other => {
            let field = payload::prop(other, "field");
            let direction = match payload::prop(other, "direction") {
                // `orderBy.direction ?? "desc"`
                JsValue::Undefined | JsValue::Null => Ok(Direction::Desc),
                JsValue::String(text) => match text.as_str() {
                    "asc" => Ok(Direction::Asc),
                    "desc" => Ok(Direction::Desc),
                    _ => Err(ProviderError::error(format!("Invalid order by direction: {text}"))),
                },
                // (No direction: SQLite's own order, ascending.)
                falsy if payload::falsy(&falsy) => Ok(Direction::Asc),
                _ => Err(ProviderError::Js { name: "TypeError", message: "modifiers is not a function".into() }),
            };
            OrderArg {
                field: Some(OrderFieldArg {
                    start_time: field == JsValue::String("startTime".into()),
                    last_frame: field == JsValue::String("lastFrame".into()),
                }),
                direction,
            }
        }
    }
}

/// `filters = []` as `applyFilters` reads it: `filters.reduce(...)` and each filter's `type`.
fn filters_arg(v: &JsValue) -> FiltersArg {
    let type_error = |message: String| ProviderError::Js { name: "TypeError", message };
    match v {
        JsValue::Undefined => Ok(Vec::new()),
        JsValue::Null => Err(type_error("Cannot read properties of null (reading 'reduce')".into())),
        JsValue::Array(items) => {
            let mut filters = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    JsValue::Undefined => return Err(type_error("Cannot read properties of undefined (reading 'type')".into())),
                    JsValue::Null => return Err(type_error("Cannot read properties of null (reading 'type')".into())),
                    JsValue::Object(object) if matches!(object.get("type"), Some(JsValue::String(_))) => {
                        // (A filter of a type the launcher knows whose fields are not what it reads is
                        // refused here: ppo-database's filters are typed.)
                        let filter: ReplayFilter = serde_json::from_value(item.to_plain())
                            .map_err(|err| type_error(format!("the filter is not what the launcher reads: {err}")))?;
                        filters.push(filter);
                    }
                    // (`switch (filter.type)` with no case for it: the query as it was.)
                    _ => filters.push(ReplayFilter::Unknown),
                }
            }
            Ok(filters)
        }
        _ => Err(type_error("e.reduce is not a function".into())),
    }
}

/// `for (const x of list.slice(0, n))` where the bundle names the list `name`: a text is cut and
/// gone through by its characters.
fn sliced(v: &JsValue, n: i64, name: &str) -> Result<Vec<JsValue>, IpcError> {
    match v {
        JsValue::Array(items) => Ok(items.iter().take(n as usize).cloned().collect()),
        JsValue::String(text) => Ok(ppo_common::js::slice(text, 0, Some(n)).chars().map(|c| JsValue::String(c.to_string())).collect()),
        nullish @ (JsValue::Undefined | JsValue::Null) => Err(payload::read(nullish, "slice").unwrap_err()),
        _ => Err(payload::thrown(format!("TypeError: {name}.slice is not a function or its return value is not iterable"))),
    }
}

/// A match id as `findReplaysForMatches` gives it to SQLite.
fn match_id_arg(v: &JsValue) -> MatchIdArg {
    if payload::falsy(v) {
        return MatchIdArg::Skip;
    }
    match v {
        JsValue::String(text) => MatchIdArg::Bound { session: text.clone(), key: text.clone() },
        JsValue::Number(n) => MatchIdArg::Bound { session: sqlite_real_text(*n), key: payload::string_of(v) },
        other if payload::is_bigint(other) => MatchIdArg::Bound { session: payload::string_of(other), key: payload::string_of(other) },
        _ => MatchIdArg::Unbindable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_database::SqliteError;

    /// A SQLite failure in the launcher's database comes as the worker's plain object `{ code }`:
    /// the page gets "[object Object]" and the rejection's log line the object as main.log's format
    /// prints it (`{ code: 'SQLITE_MISMATCH' }`, as recorded in ppo-platform's
    /// tests/golden/ipc_rejection.json).
    #[test]
    fn a_rejection_with_the_database_workers_object_is_logged_as_the_object() {
        let worker = || DatabaseError::Worker(SqliteError { code: "SQLITE_MISMATCH".into(), message: "datatype mismatch".into() });
        for err in [thrown(ProviderError::Database(worker())), thrown(worker()), IpcError::from(ProviderError::Database(worker()))] {
            assert_eq!(err.js_string(), "[object Object]");
            assert_eq!(ppo_platform::log::ipc_rejection_line(&err), "{ code: 'SQLITE_MISMATCH' }");
        }
        // An Error stays an Error.
        let sqlite = thrown(ProviderError::Database(DatabaseError::Error("no".into())));
        assert_eq!(ppo_platform::log::ipc_rejection_line(&sqlite), "Error: no");
    }
}
