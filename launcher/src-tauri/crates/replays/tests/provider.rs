//! The replay list on real folders of replay files against what the TypeScript did with the same
//! folders (tests/golden/provider.golden.ts): for every step the answer, every statement the
//! database was given with its values, the progress events and the log's lines, without a worker
//! pool and with pools of 4, 1 and 2 workers.
//!
//! The golden file's paths are Windows' (the folders are listed, joined and resolved with `path`).
#![cfg(windows)]

mod common;

use common::{base64, golden, Diffs, TempDir};
use futures::FutureExt;
use ppo_database::filters::types::ReplayFilter;
use ppo_database::repositories::{Direction, OrderField};
use ppo_database::sqlite::{all_objects, Statement};
use ppo_database::{migrate_to_latest, Database};
use ppo_replays::database_replay_provider::continuation::base64_bytes;
use ppo_replays::database_replay_provider::{DatabaseReplayProvider, OnProgress, ProviderError, TrashItem};
use ppo_replays::node_path;
use ppo_replays::replay_format::read_replay_file_info;
use ppo_replays::replay_indexing_pool::replay_indexing_pool_manager::managed_replay_indexing_pool_for;
use ppo_replays::replay_indexing_pool::ReplayIndexingPoolManager;
use ppo_replays::types::{Progress, SearchGamesResult};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `String(err)` of what the original's call rejected with. (The golden script's database is
/// better-sqlite3 in the script's own thread, whose errors are SqliteError; the launcher's is behind
/// kysely's worker, which this crate's `Database` stands for.)
fn error_text(err: &ProviderError) -> String {
    match err {
        ProviderError::Database(err) => match err.sqlite_message() {
            Some(message) => format!("SqliteError: {message}"),
            None => err.to_string(),
        },
        other => other.to_string(),
    }
}

fn order_of(step: &Value) -> (OrderField, Option<Direction>) {
    match step.get("orderBy") {
        // (The original's default.)
        None => (OrderField::StartTime, Some(Direction::Desc)),
        Some(order) => (
            serde_json::from_value(order["field"].clone()).unwrap(),
            order.get("direction").map(|direction| serde_json::from_value(direction.clone()).unwrap()),
        ),
    }
}

fn filters_of(step: &Value) -> Vec<ReplayFilter> {
    step.get("filters").map(|filters| serde_json::from_value(filters.clone()).unwrap()).unwrap_or_default()
}

/// "123ms" is "Nms", and "(123 files/sec" and "(avg 123 files/sec" have N: the times taken.
fn without_times(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')) {
            let mut end = i;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            let after: String = chars[end..].iter().take(3).collect();
            let word_ends = |n: usize| chars.get(end + n).is_none_or(|c| !(c.is_alphanumeric() || *c == '_'));
            if after.starts_with("ms") && word_ends(2) {
                out.push('N');
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    for prefix in ["(", "(avg "] {
        let mut from = 0;
        while let Some(at) = out[from..].find(" files/sec") {
            let at = from + at;
            let start = out[..at].rfind(prefix).map(|p| p + prefix.len());
            if let Some(start) = start {
                let number = &out[start..at];
                if number == "Infinity" || number == "NaN" || (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())) {
                    out.replace_range(start..at, "N");
                    from = start + 1 + " files/sec".len();
                    continue;
                }
            }
            from = at + 1;
        }
    }
    out
}

struct Run {
    dir: TempDir,
    zone: chrono_tz::Tz,
    births: BTreeSet<String>,
    db: Option<Database>,
    manager: Option<Arc<ReplayIndexingPoolManager>>,
    provider: Option<DatabaseReplayProvider>,
    statements: Arc<Mutex<Vec<Statement>>>,
    trashed: Arc<Mutex<Vec<String>>>,
    last: Option<String>,
    probes: usize,
}

impl Run {
    fn root(&self) -> String {
        self.dir.root()
    }

    /// The tree is in <dir>/tree; a step's path is one under it, or beside it with "../".
    fn real(&self, rel: &str) -> String {
        let mut parts = vec![self.root(), "tree".to_string()];
        parts.extend(rel.split('/').map(str::to_string));
        node_path::join(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    /// A file's creation time as the list has it.
    fn birth_of(path: &str) -> Option<String> {
        read_replay_file_info(&node_path::dirname(path), &node_path::basename(path)).birth_time
    }

    fn note_birth(&mut self, path: &str) {
        if let Some(birth) = Self::birth_of(path) {
            self.births.insert(birth);
        }
    }

    /// A replay without a start time of its own is listed by its file's creation time: no two
    /// files are made in the same millisecond, so the lists' order is the order the files were made
    /// in, as in the golden script. (The file system's clock is coarser than the system's: a file
    /// made beside the tree says when it has moved on.)
    fn wait_for_a_later_birth(&mut self) {
        loop {
            self.probes += 1;
            let probe = node_path::join(&[&self.root(), &format!("probe-{}", self.probes)]);
            std::fs::write(&probe, "").unwrap();
            let birth = Self::birth_of(&probe).unwrap();
            std::fs::remove_file(&probe).unwrap();
            if self.births.iter().next_back().is_none_or(|latest| birth > *latest) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn put(&mut self, rel: &str, bytes: Option<Vec<u8>>) {
        let path = self.real(rel);
        match bytes {
            None => std::fs::create_dir_all(&path).unwrap(),
            Some(bytes) => {
                std::fs::create_dir_all(node_path::dirname(&path)).unwrap();
                self.wait_for_a_later_birth();
                std::fs::write(&path, bytes).unwrap();
                self.note_birth(&path);
            }
        }
    }

    fn provider(&self) -> &DatabaseReplayProvider {
        self.provider.as_ref().unwrap()
    }

    /// A page's token whose start time is a file's creation time: "<token <birth>,ID>".
    fn token_told(&self, token: Option<&str>) -> Value {
        let Some(token) = token else {
            return ppo_ipc::js::undefined();
        };
        let text = String::from_utf8_lossy(&base64_bytes(token)).into_owned();
        for birth in &self.births {
            if let Some(rest) = text.strip_prefix(&format!("{birth},")) {
                return json!(format!("<token <birth>,{rest}>"));
            }
        }
        json!(token)
    }

    /// The folder, which is another at each run, is written <dir>; a file's creation time, <birth>.
    fn told(&self, value: &Value) -> Value {
        let dir = serde_json::to_string(&self.root()).unwrap();
        let mut text = serde_json::to_string(value).unwrap().replace(&dir[1..dir.len() - 1], "<dir>");
        for birth in &self.births {
            text = text.replace(birth, "<birth>");
        }
        serde_json::from_str(&text).unwrap()
    }

    async fn rows(&self) -> Value {
        self.db
            .as_ref()
            .unwrap()
            .call(|db| {
                let mut tables = Map::new();
                for table in ["file", "game", "player"] {
                    let rows = all_objects(db, &Statement::raw(format!("select * from \"{table}\" order by \"_id\"")))?;
                    tables.insert(table.to_string(), Value::Array(rows.into_iter().map(Value::Object).collect()));
                }
                Ok(Value::Object(tables))
            })
            .await
            .unwrap()
    }

    async fn id_of(&self, rel: &str) -> String {
        let path = self.real(rel);
        let (folder, name) = (node_path::dirname(&path), node_path::basename(&path));
        self.db
            .as_ref()
            .unwrap()
            .call(move |db| {
                let statement = Statement::new(
                    "select \"_id\" from \"file\" where \"folder\" = ? and \"name\" = ?",
                    vec![folder.as_str().into(), name.as_str().into()],
                );
                Ok(all_objects(db, &statement)?.first().map_or_else(|| "-1".to_string(), |row| row["_id"].to_string()))
            })
            .await
            .unwrap()
    }

    async fn search(&self, step: &Value, folder: Option<&str>, limit: f64, continuation: Option<&str>, on_progress: OnProgress) -> Result<SearchGamesResult, ProviderError> {
        self.provider().search_replays(folder, limit, continuation, order_of(step), &filters_of(step), Some(on_progress)).await
    }

    /// One step: what it answered (`{error}` for a rejection).
    async fn step(&mut self, step: &Value, on_progress: OnProgress) -> Value {
        let op = step["op"].as_str().unwrap();
        let folder = step.get("folder").map(|folder| self.real(folder.as_str().unwrap()));
        let folder = folder.as_deref();
        let limit = step.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
        let failed = |err: ProviderError| json!({ "error": error_text(&err) });
        match op {
            "newDb" => {
                if let Some(manager) = self.manager.take() {
                    manager.terminate().await;
                }
                if let Some(db) = self.db.take() {
                    db.destroy().await;
                }
                let db = Database::open(":memory:");
                db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
                self.manager = step["pool"].as_u64().map(|cpus| managed_replay_indexing_pool_for(cpus as usize));
                let trashed = self.trashed.clone();
                // shell.trashItem: the paths it was given; a file named "keep" is refused, the others are removed.
                let trash_item: TrashItem = Arc::new(move |path: String| {
                    let trashed = trashed.clone();
                    async move {
                        trashed.lock().unwrap().push(path.clone());
                        if path.contains("keep") {
                            return Err("Error: Failed to move item to trash".to_string());
                        }
                        std::fs::remove_file(&path).map_err(|err| err.to_string())
                    }
                    .boxed()
                });
                self.statements = Arc::new(Mutex::new(Vec::new()));
                self.provider = Some(DatabaseReplayProvider::with_options(
                    db.clone(),
                    self.manager.clone(),
                    trash_item,
                    self.zone,
                    Some(self.statements.clone()),
                ));
                self.db = Some(db);
                Value::Null
            }
            "put" => {
                let bytes = step["bytes"].as_str().map(base64);
                self.put(step["file"].as_str().unwrap(), bytes);
                Value::Null
            }
            "remove" => {
                let path = PathBuf::from(self.real(step["file"].as_str().unwrap()));
                if path.is_dir() {
                    std::fs::remove_dir_all(path).unwrap();
                } else {
                    std::fs::remove_file(path).unwrap();
                }
                Value::Null
            }
            "rename" => {
                std::fs::rename(self.real(step["file"].as_str().unwrap()), self.real(step["to"].as_str().unwrap())).unwrap();
                Value::Null
            }
            "touch" => {
                let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(1764583200.5);
                let file = std::fs::OpenOptions::new().write(true).open(self.real(step["file"].as_str().unwrap())).unwrap();
                file.set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
                Value::Null
            }
            "search" => {
                let continuation = match step.get("continuation").and_then(Value::as_str) {
                    Some("<last>") => self.last.clone(),
                    other => other.map(str::to_string),
                };
                match self.search(step, folder, limit, continuation.as_deref(), on_progress).await {
                    Ok(result) => {
                        self.last = result.continuation.clone();
                        let mut output = serde_json::to_value(&result).unwrap();
                        output["continuation"] = self.token_told(result.continuation.as_deref());
                        output
                    }
                    Err(err) => failed(err),
                }
            }
            "walk" => {
                // Every page to the end: the names, and each page's token.
                let mut pages = Vec::new();
                let mut continuation: Option<String> = None;
                for _ in 0..50 {
                    let result = match self.search(step, folder, limit, continuation.as_deref(), on_progress.clone()).await {
                        Ok(result) => result,
                        Err(err) => return failed(err),
                    };
                    let whole = serde_json::to_value(&result).unwrap();
                    pages.push(json!({
                        "names": result.files.iter().map(|f| f.file_name.clone()).collect::<Vec<_>>(),
                        "continuation": self.token_told(result.continuation.as_deref()),
                        "totalCount": whole["totalCount"],
                        "gameBuilds": whole.get("gameBuilds").cloned().unwrap_or_else(ppo_ipc::js::undefined),
                    }));
                    continuation = result.continuation;
                    if continuation.as_deref().unwrap_or("").is_empty() {
                        break;
                    }
                }
                Value::Array(pages)
            }
            "paths" => match self.provider().get_all_file_paths(folder, order_of(step), &filters_of(step)).await {
                Ok(paths) => json!(paths),
                Err(err) => failed(err),
            },
            "matches" => {
                let match_ids: Vec<String> = serde_json::from_value(step["matchIds"].clone()).unwrap();
                let folders: Vec<String> = step["folders"].as_array().unwrap().iter().map(|f| self.real(f.as_str().unwrap())).collect();
                match self.provider().find_replays_for_matches(&match_ids, &folders).await {
                    Ok(found) => {
                        // (The keys' order is part of the answer.)
                        let keys: Vec<&String> = found.iter().map(|(key, _)| key).collect();
                        let object: Map<String, Value> =
                            found.iter().map(|(key, replays)| (key.clone(), serde_json::to_value(replays).unwrap())).collect();
                        json!({ "keys": keys, "found": object })
                    }
                    Err(err) => failed(err),
                }
            }
            "players" => match self.provider().search_players(step["query"].as_str().unwrap(), limit).await {
                Ok(players) => serde_json::to_value(players).unwrap(),
                Err(err) => failed(err),
            },
            "versions" => match self.provider().version_counts().await {
                Ok(counts) => serde_json::to_value(counts).unwrap(),
                Err(err) => failed(err),
            },
            "rows" => self.rows().await,
            "load" => {
                let files: Vec<String> = step["files"].as_array().unwrap().iter().map(|f| self.real(f.as_str().unwrap())).collect();
                for file in &files {
                    // (A folder given as a file has a creation time too.)
                    if std::fs::metadata(file).is_ok() {
                        self.note_birth(file);
                    }
                }
                let provider = self.provider();
                let settled = futures::future::join_all(files.iter().map(|file| provider.load_file(file))).await;
                Value::Array(
                    settled
                        .into_iter()
                        .map(|loaded| match loaded {
                            Ok(file) => serde_json::to_value(file).unwrap(),
                            Err(err) => failed(err),
                        })
                        .collect(),
                )
            }
            "delete" => {
                self.trashed.lock().unwrap().clear();
                let mut ids = Vec::new();
                for name in step["names"].as_array().unwrap() {
                    ids.push(self.id_of(name.as_str().unwrap()).await);
                }
                ids.extend(step["more"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_string()));
                match self.provider().delete_replays(&ids).await {
                    Ok(()) => json!({ "trashed": *self.trashed.lock().unwrap() }),
                    Err(err) => failed(err),
                }
            }
            "stats" => match self.provider().calculate_game_stats(&self.real(step["file"].as_str().unwrap())).await {
                Ok(stats) => serde_json::to_value(stats).unwrap(),
                Err(err) => failed(err),
            },
            "stadium" => match self.provider().calculate_stadium_stats(&self.real(step["file"].as_str().unwrap())).await {
                Ok(None) => ppo_ipc::js::undefined(),
                Ok(Some(stats)) => stats,
                Err(err) => failed(err),
            },
            "terminate" => {
                if let Some(manager) = &self.manager {
                    manager.terminate().await;
                }
                Value::Null
            }
            "poolSize" => match &self.manager {
                Some(manager) => json!({ "size": manager.get_pool_size(), "active": manager.is_pool_active() }),
                None => json!({ "size": null, "active": null }),
            },
            "race" => {
                // Two searches at once: the first is superseded by the second.
                let folders: Vec<String> = step["folders"].as_array().unwrap().iter().map(|f| self.real(f.as_str().unwrap())).collect();
                let provider = self.provider();
                let order = (OrderField::StartTime, Some(Direction::Desc));
                let settled = futures::future::join_all(
                    folders.iter().map(|folder| provider.search_replays(Some(folder), 3.0, None, order, &[], Some(on_progress.clone()))),
                )
                .await;
                Value::Array(
                    settled
                        .into_iter()
                        .map(|searched| match searched {
                            Ok(result) => json!({
                                "names": result.files.iter().map(|f| f.file_name.clone()).collect::<Vec<_>>(),
                                "totalCount": serde_json::to_value(&result).unwrap()["totalCount"],
                            }),
                            Err(err) => failed(err),
                        })
                        .collect(),
                )
            }
            other => panic!("a step of the golden file this test does not know: {other}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_replay_list_does_what_the_typescript_does_on_the_same_folders() {
    let captured = ppo_core::log::capture();
    let file = golden("provider");
    let zone: chrono_tz::Tz = file["zone"].as_str().unwrap().parse().unwrap();
    let mut run = Run {
        dir: TempDir::new("replays-provider-"),
        zone,
        births: BTreeSet::new(),
        db: None,
        manager: None,
        provider: None,
        statements: Arc::new(Mutex::new(Vec::new())),
        trashed: Arc::new(Mutex::new(Vec::new())),
        last: None,
        probes: 0,
    };

    let mut diffs = Diffs::default();
    for (i, step) in file["steps"].as_array().unwrap().iter().enumerate() {
        let op = step["op"].as_str().unwrap();
        if op == "newDb" {
            // (A scenario starts from the tree as it was first.)
            let _ = std::fs::remove_dir_all(run.root());
            std::fs::create_dir_all(run.root()).unwrap();
            for entry in file["tree"].as_array().unwrap() {
                run.put(entry["name"].as_str().unwrap(), entry["bytes"].as_str().map(base64));
            }
        }

        let events: Arc<Mutex<Vec<Progress>>> = Arc::new(Mutex::new(Vec::new()));
        let pushed = events.clone();
        let on_progress: OnProgress = Arc::new(move |progress| pushed.lock().unwrap().push(progress));
        let output = run.step(step, on_progress).await;
        if op == "newDb" {
            run.statements.lock().unwrap().clear();
            captured.take();
        }

        let statements: Vec<Value> = std::mem::take(&mut *run.statements.lock().unwrap())
            .iter()
            .map(|s| json!({ "sql": s.sql, "parameters": s.parameters.iter().map(|p| p.to_json()).collect::<Vec<_>>() }))
            .collect();
        let mut log: Vec<String> =
            captured.take().iter().map(|line| without_times(&format!("{} ({}): {}", line.level.name(), line.scope, line.text))).collect();
        let mut theirs_log: Vec<String> = step["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
        if op == "race" {
            // (Two searches' lines, each in its order; how they fall between each other is the moment's.)
            log.sort();
            theirs_log.sort();
        }

        let case = format!("step {i} {}", {
            let mut told = step.as_object().unwrap().clone();
            for key in ["output", "statements", "events", "log", "bytes"] {
                told.remove(key);
            }
            Value::Object(told)
        });
        diffs.check(&format!("{case}: output"), &run.told(&output), &step["output"]);
        diffs.check(&format!("{case}: statements"), &run.told(&Value::Array(statements)), &step["statements"]);
        diffs.check(&format!("{case}: events"), &serde_json::to_value(&*events.lock().unwrap()).unwrap(), &step["events"]);
        diffs.check(&format!("{case}: log"), &run.told(&json!(log)), &json!(theirs_log));
    }

    if let Some(manager) = run.manager.take() {
        manager.terminate().await;
    }
    diffs.finish("provider");
}
