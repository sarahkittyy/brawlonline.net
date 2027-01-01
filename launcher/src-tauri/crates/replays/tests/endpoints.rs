//! The module's endpoints as the page calls them, against the recorded answers on the same
//! folder of replays (tests/golden/endpoints.json): each channel's answer as the bridge sends
//! it or its rejection's text, the events and the log's lines; and what `setup` gives the caller
//! for the Dolphin manager and the app.
//!
//! The golden file's paths are Windows'.
#![cfg(windows)]

mod common;

use common::{base64, golden, without_times, Diffs, TempDir};
use futures::FutureExt;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_replays::database_replay_provider::continuation::base64_bytes;
use ppo_replays::database_replay_provider::TrashItem;
use ppo_replays::highlights::highlight_service::HighlightSettings;
use ppo_replays::highlights::types::ManualClip;
use ppo_common::node_path;
use ppo_replays::rebase_replay_paths::FolderMove;
use ppo_replays::replay_format::read_replay_file_info;
use ppo_replays::replay_indexing_pool::replay_indexing_pool_manager::managed_replay_indexing_pool_for;
use ppo_replays::setup::setup_with_pool;
use ppo_replays::{Replays, ReplaysSetup};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A time taken is written N ("12ms", "(34 files/sec", "in 6 ms:").
fn log_line(line: &str) -> String {
    let line = without_times(line);
    match (line.find(" in "), line.find(" ms: ")) {
        (Some(from), Some(to)) if from < to && line[from + 4..to].bytes().all(|b| b.is_ascii_digit()) => {
            format!("{} in N{}", &line[..from], &line[to..])
        }
        _ => line,
    }
}

struct Folder {
    dir: TempDir,
    births: BTreeSet<String>,
    probes: usize,
}

impl Folder {
    fn root(&self) -> String {
        self.dir.root()
    }

    fn real(&self, rel: &str) -> String {
        let mut parts = vec![self.root()];
        parts.extend(rel.split('/').filter(|part| !part.is_empty()).map(str::to_string));
        node_path::join(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn birth_of(path: &str) -> Option<String> {
        read_replay_file_info(&node_path::dirname(path), &node_path::basename(path)).birth_time
    }

    /// No two files are made in the same millisecond (see tests/provider.rs).
    fn wait_for_a_later_birth(&mut self) {
        loop {
            self.probes += 1;
            let probe = self.real(&format!("probe-{}", self.probes));
            std::fs::write(&probe, "").unwrap();
            let birth = Self::birth_of(&probe).unwrap();
            std::fs::remove_file(&probe).unwrap();
            if self.births.iter().next_back().is_none_or(|latest| birth > *latest) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn put(&mut self, rel: &str, bytes: &[u8], mtime: f64) {
        let path = self.real(rel);
        std::fs::create_dir_all(node_path::dirname(&path)).unwrap();
        self.wait_for_a_later_birth();
        std::fs::write(&path, bytes).unwrap();
        self.births.insert(Self::birth_of(&path).unwrap());
        let time = std::time::UNIX_EPOCH + Duration::from_secs_f64(mtime);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
    }

    /// A text of a payload: "<dir>" is the folder, with "/" for the separator after it.
    fn given(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => match text.strip_prefix("<dir>") {
                Some(rest) => json!(self.real(rest)),
                None => value.clone(),
            },
            Value::Array(items) => Value::Array(items.iter().map(|item| self.given(item)).collect()),
            Value::Object(fields) => Value::Object(fields.iter().map(|(key, field)| (key.clone(), self.given(field))).collect()),
            other => other.clone(),
        }
    }

    /// The folder is written <dir>; a file's creation time, <birth>.
    fn told(&self, value: &Value) -> Value {
        let dir = serde_json::to_string(&self.root()).unwrap();
        let mut text = serde_json::to_string(value).unwrap().replace(&dir[1..dir.len() - 1], "<dir>");
        for birth in &self.births {
            text = text.replace(birth, "<birth>");
        }
        serde_json::from_str(&text).unwrap()
    }

    /// A page's token that holds a creation time: "<token <birth>,ID>".
    fn token_told(&self, token: &Value) -> Value {
        let Some(token) = token.as_str() else {
            return token.clone();
        };
        let text = String::from_utf8_lossy(&base64_bytes(token)).into_owned();
        for birth in &self.births {
            if let Some(rest) = text.strip_prefix(&format!("{birth},")) {
                return json!(format!("<token <birth>,{rest}>"));
            }
        }
        json!(token)
    }
}

struct Wired {
    registry: Registry,
    recorded: Arc<RecordedEvents>,
    replays: Replays,
    trashed: Arc<Mutex<Vec<String>>>,
}

fn wire(folder: &Folder, user_data: String, is_development: bool) -> Wired {
    let recorded = RecordedEvents::new();
    let trashed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let given = trashed.clone();
    // shell.trashItem: the paths it was given; the file is removed, and a file that is not there is the bin's refusal.
    let trash_item: TrashItem = Arc::new(move |path: String| {
        let given = given.clone();
        async move {
            given.lock().unwrap().push(path.clone());
            std::fs::remove_file(&path).map_err(|err| err.to_string())
        }
        .boxed()
    });
    let clips: Arc<Mutex<Vec<ManualClip>>> = Arc::new(Mutex::new(Vec::new()));
    let (kept, saved) = (clips.clone(), clips);
    let (root, folders) = (folder.real("replays"), vec![folder.real("replays"), folder.real("missing")]);
    let (spectate, room_watch) = (folder.real("Spectate"), folder.real("Online/RoomWatch"));
    let mut registry = Registry::new();
    // (The recording's computer has 8 cores: 4 indexing workers.)
    let replays = setup_with_pool(
        &mut registry,
        Events::new(recorded.clone()),
        ReplaysSetup {
            user_data,
            locale: "en-US".to_string(),
            is_development,
            migrations_folder: PathBuf::from("migrations"),
            trash_item,
            highlight_settings: Arc::new(|| HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() }),
            replay_folders: Arc::new(move || folders.clone()),
            manual_clips: Arc::new(move || kept.lock().unwrap().clone()),
            save_manual_clips: Arc::new(move |clips| {
                *saved.lock().unwrap() = clips;
                async { Ok(()) }.boxed()
            }),
            removed_hotkey_clips: Arc::new(Vec::new),
            root_slp_path: Arc::new(move || root.clone()),
            spectate_dir: Arc::new(move || spectate.clone()),
            room_watch_dir: Arc::new(move || room_watch.clone()),
            save_spectated: Arc::new(|| true),
        },
        managed_replay_indexing_pool_for(8),
    );
    Wired { registry, recorded, replays, trashed }
}

/// The log is the process's: the test that compares its lines runs alone.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_answer_as_recorded() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let captured = ppo_core::log::capture();
    let file = golden("endpoints");
    let mut folder = Folder { dir: TempDir::new("replays-endpoints-"), births: BTreeSet::new(), probes: 0 };
    for entry in file["files"].as_array().unwrap() {
        folder.put(entry["name"].as_str().unwrap(), &base64(entry["bytes"].as_str().unwrap()), entry["mtime"].as_f64().unwrap());
    }
    std::fs::create_dir_all(folder.real("replays/empty")).unwrap();
    std::fs::create_dir_all(folder.real("moved")).unwrap();

    // (The recording's database is in memory, as a development run's is.)
    let Wired { registry, recorded, replays, trashed } = wire(&folder, folder.real("userData"), true);
    let mut channels = registry.channels();
    let mut theirs: Vec<String> = file["channels"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
    // (Channels added after the recording: Matches & Replays' listGames.)
    channels.retain(|c| c != "listGames" && !c.ends_with("HighlightStrings"));
    channels.sort();
    theirs.sort();
    assert_eq!(channels, theirs);
    replays.provider().await.unwrap();
    // (The first line is setup's; the database's own lines follow, which the recording's stand-in for it has not.)
    let setup_log = captured.take();
    ppo_common::assert_json_eq!(json!([format!("{} ({}): {}", setup_log[0].level.name(), setup_log[0].scope, setup_log[0].text)]), file["setupLog"]);

    let mut diffs = Diffs::default();
    let mut last = Value::Null;
    for (i, step) in file["steps"].as_array().unwrap().iter().enumerate() {
        let mut sent: Vec<(String, Value)> = Vec::new();
        let output = match step["op"].as_str().unwrap() {
            "invoke" => {
                let channel = step["channel"].as_str().unwrap();
                let mut payload = folder.given(&step["payload"]);
                if payload.get("continuation") == Some(&json!("<last>")) {
                    payload["continuation"] = last.clone();
                }
                let answered = registry.invoke(channel, payload).unwrap_or_else(|| panic!("no handler of {channel}")).await;
                let output = match answered {
                    Ok(mut answer) => {
                        if channel == "searchGames" {
                            last = answer["continuation"].clone();
                            answer["continuation"] = folder.token_told(&last);
                        }
                        answer
                    }
                    Err(err) => {
                        // (The recording's database is better-sqlite3 on its own thread, whose errors are
                        // SqliteError; the launcher's is behind a database worker, from which an error
                        // arrives as an object without a text.)
                        let theirs = step["output"]["error"].as_str().unwrap_or("");
                        if err.js_string() == "[object Object]" && theirs.starts_with("SqliteError: ") {
                            json!({ "error": theirs })
                        } else {
                            json!({ "error": err.js_string() })
                        }
                    }
                };
                // (Events that follow the answer: the Highlights tab's fill.)
                if let Some(wait) = step.get("wait").and_then(Value::as_u64) {
                    let mut waited = 0;
                    loop {
                        sent.extend(recorded.take());
                        if sent.len() >= wait as usize || waited >= 5000 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        waited += 10;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                output
            }
            "rebase" => {
                let folder_move =
                    FolderMove { from: folder.real(&step["from"].as_str().unwrap()[5..]), to: folder.real(&step["to"].as_str().unwrap()[5..]) };
                match replays.rebase_replay_paths(&folder_move).await {
                    Ok(()) => ppo_ipc::js::undefined(),
                    Err(err) => json!({ "error": err.to_string() }),
                }
            }
            "marks" => {
                let paths: Vec<String> = serde_json::from_value(folder.given(&step["paths"])).unwrap();
                serde_json::to_value(replays.replay_marks(&paths).await).unwrap()
            }
            "quit" => {
                replays.quit().await;
                Value::Null
            }
            other => panic!("a step of the golden file this test does not know: {other}"),
        };
        sent.extend(recorded.take());
        let events: Vec<Value> = sent.into_iter().map(|(channel, payload)| json!([channel, payload])).collect();
        // (The recording's highlights worker cannot start and its lines are left out; the
        // worker's own lines are tests/highlights_worker.rs'.)
        let log: Vec<String> = captured
            .take()
            .iter()
            .map(|line| log_line(&format!("{} ({}): {}", line.level.name(), line.scope, line.text)))
            .filter(|line| !(line.starts_with("debug (): ") && line.contains("[highlights]")))
            .collect();
        let theirs_log: Vec<String> = step["log"].as_array().unwrap().iter().map(|line| common::as_in_the_launcher(log_line(line.as_str().unwrap()))).collect();

        let mut case = step.as_object().unwrap().clone();
        for key in ["output", "events", "log"] {
            case.remove(key);
        }
        let case = format!("step {i} {}", Value::Object(case));
        diffs.check(&format!("{case}: output"), &folder.told(&output), &step["output"]);
        diffs.check(&format!("{case}: events"), &folder.told(&Value::Array(events)), &step["events"]);
        diffs.check(&format!("{case}: log"), &folder.told(&json!(log)), &json!(theirs_log));
    }
    diffs.check("the files given to the bin", &folder.told(&json!(*trashed.lock().unwrap())), &file["trashed"]);
    diffs.finish("endpoints");
}

/// setup's other way: the database is `<userData>/replays.sqlite`, and where that cannot be
/// opened the launcher says so in its log and lists replays from a database in memory.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_database_is_in_the_user_data_folder_or_in_memory_when_it_cannot_be() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let folder = Folder { dir: TempDir::new("replays-endpoints-db-"), births: BTreeSet::new(), probes: 0 };
    std::fs::create_dir_all(folder.real("userData")).unwrap();
    std::fs::create_dir_all(folder.real("replays")).unwrap();

    let wired = wire(&folder, folder.real("userData"), false);
    wired.replays.provider().await.unwrap();
    assert!(std::fs::metadata(folder.real("userData/replays.sqlite")).is_ok());
    let answer = wired.registry.invoke("searchGames", json!({ "folderPath": folder.real("replays") })).unwrap().await.unwrap();
    ppo_common::assert_json_eq!(answer["totalCount"], json!(0));
    wired.replays.quit().await;
    // (Closed, which the launcher never does: Windows keeps the folder of an open file.)
    wired.replays.database().await.unwrap().destroy().await;

    // (A file where the user data folder should be: no database can be made in it.)
    std::fs::write(folder.real("not-a-folder"), "x").unwrap();
    let wired = wire(&folder, folder.real("not-a-folder"), false);
    wired.replays.provider().await.unwrap();
    let answer = wired.registry.invoke("replayVersionCounts", json!({})).unwrap().await.unwrap();
    ppo_common::assert_json_eq!(answer, json!([]));
    wired.replays.quit().await;
    wired.replays.database().await.unwrap().destroy().await;
    drop(wired);

    let root = folder.dir.0.clone();
    drop(folder);
    assert!(!root.exists(), "the test's folder is left behind: {}", root.display());
}
