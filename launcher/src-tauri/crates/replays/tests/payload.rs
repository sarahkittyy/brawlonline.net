//! The 12 endpoints given payloads of every wrong shape, against what setup.ts answered with the
//! same payloads on the same folder (tests/golden/payload.golden.ts): the answer as the bridge
//! sends it or the rejection's text, the events, the log's lines, and the files given to the bin.
//!
//! Three things the golden file has that the port cannot give, each compared as named here:
//! - a null payload, and an `undefined` in a list, arrive as the bridge sends them, which is the
//!   same as no payload and a null (ppo_ipc's `plain`): those steps are compared with the step of
//!   the value they arrive as;
//! - texts that name a variable are the launcher's bundle's (`e.map is not a function`), where the
//!   golden script ran the TypeScript (`rootFolders.map is not a function`);
//! - a Date's text names its zone by the IANA name (V8: ICU's long name).
//!
//! The golden file's paths are Windows'.
#![cfg(windows)]

mod common;

use common::{base64, golden, Diffs, TempDir};
use futures::FutureExt;
use ppo_common::node_path;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_replays::database_replay_provider::continuation::base64_bytes;
use ppo_replays::database_replay_provider::TrashItem;
use ppo_replays::highlights::highlight_service::HighlightSettings;
use ppo_replays::highlights::types::ManualClip;
use ppo_replays::replay_format::read_replay_file_info;
use ppo_replays::replay_indexing_pool::replay_indexing_pool_manager::managed_replay_indexing_pool_for;
use ppo_replays::setup::setup_with_pool;
use ppo_replays::ReplaysSetup;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The TypeScript's names in V8's texts, and the launcher's bundle's (release/app/dist/main/app.js).
const BUNDLE_NAMES: [(&str, &str); 7] = [
    ("rootFolders.map", "e.map"),
    ("fileIds.map", "e.map"),
    ("folder.endsWith", "n.endsWith"),
    ("filters.reduce", "e.reduce"),
    ("query.trim", "e.trim"),
    ("matchIds.slice", "e.slice"),
    ("folders.slice", "t.slice"),
];

/// "123ms", "12 ms" are "Nms"; "(123 files/sec" has N.
fn without_times(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let mut end = i;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            let mut unit = end;
            if chars.get(unit) == Some(&' ') {
                unit += 1;
            }
            let word_ends = chars.get(unit + 2).is_none_or(|c| !c.is_alphanumeric());
            if chars.get(unit) == Some(&'m') && chars.get(unit + 1) == Some(&'s') && word_ends {
                out.push_str("Nms");
                i = unit + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    common::without_times(&out)
}

/// A Date's text without its zone's name: "GMT+0100 (...)".
fn without_zone_names(text: &str) -> String {
    let mut out = text.to_string();
    let mut from = 0;
    while let Some(at) = out[from..].find(" GMT") {
        let at = from + at;
        match (out[at..].find(" ("), out[at..].find(')')) {
            (Some(open), Some(close)) if open < close && open <= 9 => {
                out.replace_range(at + open..at + close + 1, " (zone)");
                from = at + open + 7;
            }
            _ => from = at + 4,
        }
    }
    out
}

/// A game listed for the working folder itself (a stats call given "" indexes it) is dated by the
/// folder's creation time, which is the test's working folder's here and the script's there.
fn without_working_folder_dates(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(without_working_folder_dates),
        Value::Object(fields) => {
            if fields.get("fullPath") == Some(&json!("<cwd>")) {
                if let Some(game) = fields.get_mut("game").and_then(Value::as_object_mut) {
                    game.insert("startTime".into(), json!("<the working folder's creation>"));
                }
            }
            fields.values_mut().for_each(without_working_folder_dates);
        }
        _ => {}
    }
}

struct Folder {
    dir: TempDir,
    births: BTreeSet<String>,
    cwd: String,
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

    fn put(&mut self, rel: &str, bytes: &[u8], mtime: f64) {
        let path = self.real(rel);
        std::fs::create_dir_all(node_path::dirname(&path)).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let time = std::time::UNIX_EPOCH + Duration::from_secs_f64(mtime);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
        drop(file);
        let birth = read_replay_file_info(&node_path::dirname(&path), &node_path::basename(&path)).birth_time.unwrap();
        self.births.insert(birth);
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

    /// The folder is <dir>, the working folder <cwd>, a file's creation time <birth>.
    fn told(&self, value: &Value) -> Value {
        let quoted = |text: &str| {
            let json = serde_json::to_string(text).unwrap();
            json[1..json.len() - 1].to_string()
        };
        let mut text = serde_json::to_string(value).unwrap().replace(&quoted(&self.root()), "<dir>").replace(&quoted(&self.cwd), "<cwd>");
        for birth in &self.births {
            text = text.replace(birth, "<birth>");
        }
        serde_json::from_str(&without_times(&text)).unwrap()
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

/// The log is the process's: the tests that read it run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let file = golden("payload");
    // (The golden file's dates are in its zone.)
    std::env::set_var("TZ", file["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let mut folder = Folder { dir: TempDir::new("replays-payload-"), births: BTreeSet::new(), cwd };
    for entry in file["files"].as_array().unwrap() {
        folder.put(entry["name"].as_str().unwrap(), &base64(entry["bytes"].as_str().unwrap()), entry["mtime"].as_f64().unwrap());
    }

    let recorded = RecordedEvents::new();
    let trashed: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let (given_to_bin, root) = (trashed.clone(), folder.root());
    // shell.trashItem: only a file of the test's folder goes (a file id can name the working folder).
    let trash_item: TrashItem = Arc::new(move |path: String| {
        let (given, root) = (given_to_bin.clone(), root.clone());
        async move {
            given.lock().unwrap().push(path.clone());
            if !path.starts_with(&format!("{root}\\")) || !std::path::Path::new(&path).is_file() {
                return Err("not a file of the folder".to_string());
            }
            std::fs::remove_file(&path).map_err(|err| err.to_string())
        }
        .boxed()
    });
    let clips: Arc<Mutex<Vec<ManualClip>>> = Arc::new(Mutex::new(Vec::new()));
    let (kept, saved) = (clips.clone(), clips);
    let (root_slp, folders) = (folder.real("replays"), vec![folder.real("replays")]);
    let (spectate, room_watch) = (folder.real("Spectate"), folder.real("Online/RoomWatch"));
    let mut registry = Registry::new();
    let replays = setup_with_pool(
        &mut registry,
        Events::new(recorded.clone()),
        ReplaysSetup {
            user_data: folder.real("userData"),
            locale: "en-US".to_string(),
            is_development: true,
            migrations_folder: PathBuf::from("migrations"),
            trash_item,
            highlight_settings: Arc::new(|| HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() }),
            replay_folders: Arc::new(move || folders.clone()),
            manual_clips: Arc::new(move || kept.lock().unwrap().clone()),
            save_manual_clips: Arc::new(move |clips| {
                *saved.lock().unwrap() = clips;
                async { Ok(()) }.boxed()
            }),
            root_slp_path: Arc::new(move || root_slp.clone()),
            spectate_dir: Arc::new(move || spectate.clone()),
            room_watch_dir: Arc::new(move || room_watch.clone()),
        },
        managed_replay_indexing_pool_for(8),
    );
    replays.provider().await.unwrap();

    // (The list is indexed once and the Highlights tab filled before the steps.)
    registry.invoke("searchGames", json!({ "folderPath": folder.real("replays") })).unwrap().await.unwrap();
    registry.invoke("getAllHighlights", json!({})).unwrap().await.unwrap();
    let mut sent = 0;
    for _ in 0..1000 {
        sent += recorded.take().len();
        if sent >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    recorded.take();
    captured.take();

    let steps = file["steps"].as_array().unwrap();
    let of = |channel: &str, name: &str| -> &Value {
        steps.iter().find(|s| s["channel"] == channel && s["name"] == name).unwrap_or_else(|| panic!("no step {channel} {name}"))
    };
    let mut diffs = Diffs::default();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let name = step["name"].as_str().unwrap();
        let payload = folder.given(&step["payload"]);
        let answered = registry.invoke(channel, payload).unwrap_or_else(|| panic!("no handler of {channel}")).await;
        let mut got = match answered {
            Ok(mut answer) => {
                if channel == "searchGames" {
                    answer["continuation"] = folder.token_told(&answer["continuation"]);
                }
                json!({ "result": answer })
            }
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(Duration::from_millis(if channel == "getAllHighlights" { 100 } else { 5 })).await;
        let events: Vec<Value> = recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect();
        let log: Vec<String> = captured
            .take()
            .iter()
            .map(|line| format!("{} ({}): {}", line.level.name(), line.scope, line.text))
            .filter(|line| !line.contains("[highlights]") && !line.contains("highlights worker:"))
            .collect();
        got["events"] = json!(events);
        got["log"] = json!(log);
        let got = folder.told(&got);

        // What the step's payload arrives as.
        let theirs = if name == "payload null" {
            of(channel, "payload no payload")
        } else if name.contains("[undefined]") {
            of(channel, &name.replace("[undefined]", "[null]"))
        } else {
            step
        };
        let mut expected = json!({});
        for key in ["result", "error", "events", "log"] {
            if let Some(v) = theirs.get(key) {
                expected[key] = v.clone();
            }
        }
        let mut text = serde_json::to_string(&expected).unwrap();
        // (A step compared with another one's answer: that one's search had its own number.)
        let substituted = !std::ptr::eq(theirs, step);
        let numbered = |text: String| {
            if !substituted {
                return text;
            }
            let mut out = String::new();
            for (i, part) in text.split("[Request ").enumerate() {
                if i > 0 {
                    out.push_str("[Request N");
                    out.push_str(part.trim_start_matches(|c: char| c.is_ascii_digit()));
                } else {
                    out.push_str(part);
                }
            }
            out
        };
        text = numbered(text);
        let got: Value = serde_json::from_str(&numbered(serde_json::to_string(&got).unwrap())).unwrap();
        for (source, bundle) in BUNDLE_NAMES {
            text = text.replace(source, bundle);
        }
        let mut expected: Value = serde_json::from_str(&without_zone_names(&text)).unwrap();
        let mut got: Value = serde_json::from_str(&without_zone_names(&serde_json::to_string(&got).unwrap())).unwrap();
        without_working_folder_dates(&mut expected);
        without_working_folder_dates(&mut got);
        diffs.check(&format!("step {i} {channel} {name}"), &got, &expected);
    }
    diffs.check("the files given to the bin", &folder.told(&json!(*trashed.lock().unwrap())), &file["trashed"]);
    replays.quit().await;
    replays.database().await.unwrap().destroy().await;
    diffs.finish("payload");
}
