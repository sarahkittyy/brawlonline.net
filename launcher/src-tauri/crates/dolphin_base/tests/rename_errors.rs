//! The writes that put a temporary file in place with `fs.promises.rename`, when something is at
//! the target (a folder with a file, a read-only file, a file held open): the golden file of
//! tests/golden/rename_errors.json. Compared: the answer or `String(err)` and `err.code`, the
//! lines logged, the files left. Its own test binary: it collects the process's log.

#[path = "cases/support.rs"]
#[allow(dead_code)]
mod support;

use futures::future::BoxFuture;
use ppo_dolphin_base::hand_off_target::CREATE_ROOM;
use ppo_dolphin_base::input_delay_handoff::{write_input_delay_request, InputDelayChange};
use ppo_dolphin_base::quit_if_idle::{close_if_idle, QuitIfIdleOptions};
use ppo_dolphin_base::room_handoff::write_room_request;
use ppo_dolphin_base::room_watch_files::{RoomWatchFiles, RoomWatchFilesDeps};
use ppo_dolphin_base::snapshot_makers::{SnapshotEngine, SnapshotMakers, SnapshotMakersOptions, SnapshotTarget};
use ppo_dolphin_base::types::PlaybackOverlayFile;
use ppo_dolphin_base::DolphinError;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use support::{assert_json, golden, TempDir};

/// The golden's `scrub`: the scratch folder, random ids, ISO times and the maker's duration.
fn scrub(text: &str, root: &str) -> String {
    let text = text.replace(root, "<tmp>");
    let bytes = text.as_bytes();
    let is_id = |s: &[u8]| {
        s.len() == 36
            && s.iter().enumerate().all(|(i, &b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
                }
            })
    };
    let is_time = |s: &[u8]| {
        let pattern = b"dddd-dd-ddTdd:dd:dd.dddZ";
        s.len() == pattern.len() && s.iter().zip(pattern).all(|(&b, &p)| if p == b'd' { b.is_ascii_digit() } else { b == p })
    };
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if i + 36 <= bytes.len() && is_id(&bytes[i..i + 36]) {
            out.push_str("<id>");
            i += 36;
        } else if i + 24 <= bytes.len() && is_time(&bytes[i..i + 24]) {
            out.push_str("<time>");
            i += 24;
        } else {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    // "made in <digits> ms"
    let mut done = String::new();
    let mut rest = out.as_str();
    while let Some(at) = rest.find("made in ") {
        done.push_str(&rest[..at + 8]);
        let tail = &rest[at + 8..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && tail[digits..].starts_with(" ms") {
            done.push_str("<n>");
            rest = &tail[digits..];
        } else {
            rest = tail;
        }
    }
    done + rest
}

fn listing(dir: &Path, prefix: &str, root: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        if std::fs::symlink_metadata(&p).unwrap().is_dir() {
            out.push(format!("{prefix}{name}/"));
            out.extend(listing(&p, &format!("{prefix}{name}/"), root));
        } else {
            let text: String = std::fs::read(&p).unwrap().iter().map(|&b| char::from(b)).collect();
            out.push(scrub(&format!("{prefix}{name}: {text}"), root));
        }
    }
    out
}

/// What the golden's `prepare` puts at `target`; answers the handles held open (shared for reading,
/// writing and deleting, as Node opens a file).
#[cfg(windows)]
fn prepare(target: &Path, setup: &str) -> Vec<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    match setup {
        "none" => Vec::new(),
        "folder with a file" => {
            std::fs::create_dir(target).unwrap();
            std::fs::write(target.join("inside"), "y").unwrap();
            Vec::new()
        }
        "read-only" => {
            std::fs::write(target, "old").unwrap();
            let mut permissions = std::fs::metadata(target).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(target, permissions).unwrap();
            Vec::new()
        }
        "held" => {
            std::fs::write(target, "old").unwrap();
            vec![std::fs::OpenOptions::new().read(true).share_mode(7).open(target).unwrap()]
        }
        other => panic!("no setup {other}"),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn cobalt() -> SnapshotTarget {
    SnapshotTarget {
        engine: SnapshotEngine::Dolphin,
        key: "Cobalt:ee8a6422b0cd2077861a51574b09e742".into(),
        name: "Cobalt X".into(),
        card: String::new(),
        boot: String::new(),
        folder: None,
    }
}

async fn run(call: &str, dir: &str, logged: &Arc<Mutex<Vec<String>>>) -> Result<Option<String>, DolphinError> {
    match call {
        "writeInputDelayRequest" => {
            write_input_delay_request(dir, InputDelayChange { input_delay: Some(2.0), offline_delay: None }, now_ms()).await.map(|_| None)
        }
        "writeRoomRequest" => write_room_request(dir, CREATE_ROOM, now_ms(), None, None).await.map(|_| None),
        "closeIfIdle" => {
            let sleep: ppo_dolphin_base::room_handoff::SleepFn = Arc::new(|_| -> BoxFuture<'static, ()> { Box::pin(async {}) });
            let opts = QuitIfIdleOptions { answer_timeout_ms: Some(0), sleep: Some(sleep), ..Default::default() };
            close_if_idle(dir, &|| true, opts).await.map(|closed| Some(closed.to_string()))
        }
        "RoomWatchFiles overlay" => {
            let dir = dir.to_string();
            let files = RoomWatchFiles::new(RoomWatchFilesDeps {
                online_dir: Box::new(move || Some(dir.clone())),
                overlay: Box::new(|| Some(PlaybackOverlayFile::from_raw(json!({ "accent": "#3366ff", "toasts": [] })))),
                on_status: Box::new(|_| {}),
            });
            files.tick().await;
            Ok(None)
        }
        "SnapshotMakers record" => {
            let sav = ppo_dolphin_base::node_path::join(&[dir, "snap", "Cobalt.sav"]);
            let record = ppo_dolphin_base::node_path::join(&[dir, "made.json"]);
            let makers = SnapshotMakers::new(SnapshotMakersOptions {
                busy: Box::new(|| false),
                targets: Box::new(|| Box::pin(async { Ok(vec![cobalt()]) })),
                inputs: Box::new(|_| Box::pin(async { Ok(vec!["save 1".to_string()]) })),
                snapshot_path: {
                    let sav = sav.clone();
                    Box::new(move |_| sav.clone())
                },
                make: Box::new(move |_, _| {
                    let sav = sav.clone();
                    Box::pin(async move {
                        std::fs::create_dir_all(Path::new(&sav).parent().unwrap()).unwrap();
                        std::fs::write(&sav, "sav").unwrap();
                        std::fs::write(sav.replace(".sav", ".json"), "{}").unwrap();
                        Ok(true)
                    })
                }),
                record_file: Box::new(move || record.clone()),
                parts_file: None,
                input_names: &[],
                log: {
                    let logged = logged.clone();
                    Box::new(move |message| logged.lock().unwrap().push(format!("maker {message}")))
                },
                interval_ms: None,
                fingerprint: None,
                idle_ms: Some(0),
                now: Some(Arc::new(|| 0)),
            });
            makers.kick();
            makers.look_ended().await;
            Ok(None)
        }
        other => panic!("no call {other}"),
    }
}

#[cfg(windows)]
#[tokio::test]
async fn golden_a_write_whose_target_is_in_the_way_fails_as_libuvs_rename() {
    let g = golden("rename_errors");
    let captured = ppo_core::log::capture();
    let tmp = TempDir::new("rename-errors-");
    let root = tmp.str().replace('/', "\\");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 20);
    let targets = [
        ("writeInputDelayRequest", "input-delay.json"),
        ("writeRoomRequest", "join-room.json"),
        ("closeIfIdle", "quit-if-idle.json"),
        ("RoomWatchFiles overlay", "room-watch-overlay.json"),
        ("SnapshotMakers record", "made.json"),
    ];
    for (i, case) in cases.iter().enumerate() {
        let call = case["call"].as_str().unwrap();
        let setup = case["setup"].as_str().unwrap();
        let target = targets.iter().find(|(c, _)| *c == call).unwrap().1;
        let c = Path::new(&root).join(format!("c{i}"));
        std::fs::create_dir_all(&c).unwrap();
        let handles = prepare(&c.join(target), setup);
        let logged: Arc<Mutex<Vec<String>>> = Arc::default();
        captured.take();
        let answer = run(call, &c.to_string_lossy(), &logged).await;
        drop(handles);
        let mut lines: Vec<String> = captured
            .take()
            .into_iter()
            .map(|line| format!("{} [{}] {}", format!("{:?}", line.level).to_lowercase(), line.scope, line.text))
            .collect();
        lines.extend(logged.lock().unwrap().drain(..));
        let files = listing(&c, "", &root);
        let target_path = c.join(target);
        if let Ok(meta) = std::fs::symlink_metadata(&target_path) {
            if meta.is_file() {
                let mut permissions = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                std::fs::set_permissions(&target_path, permissions).unwrap();
            }
        }
        let mut got = json!({ "call": call, "setup": setup });
        let object = got.as_object_mut().unwrap();
        match answer {
            Ok(result) => {
                object.insert("result".into(), result.map_or(Value::Null, Value::String));
            }
            Err(err) => {
                object.insert("error".into(), json!(scrub(&err.js_string(), &root)));
                object.insert("code".into(), err.code.map_or(Value::Null, |c| json!(c)));
            }
        }
        object.insert("logged".into(), json!(lines.iter().map(|l| scrub(l, &root)).collect::<Vec<_>>()));
        object.insert("files".into(), json!(files));
        assert_json(&got, case, format!("case {i} ({call} {setup})"));
    }
}
