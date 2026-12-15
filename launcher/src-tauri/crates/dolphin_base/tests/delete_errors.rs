//! The single-file deletes of clearInputDelayRequest, clearRoomRequest, deletePlayKeyFile and
//! keepCrashLog when the file is read-only or another program holds it open (with and without
//! FILE_SHARE_DELETE): the golden file of tests/golden/delete_errors.golden.ts. Compared: the
//! answer or `String(err)` and `err.code`, the folder while the file is held and after the holder
//! has let go (a file deleted while held shared for delete stays, pending, until then).

#[path = "port/support.rs"]
#[allow(dead_code)]
mod support;

#[path = "port/playkey.rs"]
#[allow(dead_code)]
mod playkey;

use chrono::{Local, TimeZone};
use ppo_dolphin_base::crash_log::try_keep_crash_log;
use ppo_dolphin_base::input_delay_handoff::clear_input_delay_request;
use ppo_dolphin_base::playkey::delete_play_key_file;
use ppo_dolphin_base::room_handoff::clear_room_request;
use playkey::KeyOnly;
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use support::{assert_json, golden, TempDir};

/// The golden script's `listing`: a file pending deletion is one Node's lstat refuses (EPERM).
fn listing(dir: &Path, root: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_READ_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT.
            let opened =
                std::fs::OpenOptions::new().access_mode(0x80).share_mode(7).custom_flags(0x0200_0000 | 0x0020_0000).open(&p);
            if let Err(err) = opened {
                out.push(format!("{name} ({})", ppo_common::node_error::code_of(&err)));
                continue;
            }
        }
        let meta = std::fs::symlink_metadata(&p).unwrap();
        let text: String = std::fs::read(&p).unwrap().iter().map(|&b| char::from(b)).collect();
        let read_only = if meta.permissions().readonly() { " (read-only)" } else { "" };
        out.push(format!("{name}: {text}{read_only}").replace(root, "<tmp>"));
    }
    out
}

fn hold(file: &Path, share: &str) -> Child {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ppo-file-holder"))
        .arg(file)
        .arg(share)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "held", "the holder of {}", file.display());
    child
}

fn release(mut child: Child) {
    drop(child.stdin.take());
    let status = child.wait().unwrap();
    assert!(status.success(), "the holder exited with {status}");
}

fn writable(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        let mut permissions = std::fs::metadata(&p).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&p, permissions).unwrap();
    }
}

#[cfg(windows)]
#[tokio::test]
async fn golden_a_read_only_or_held_file_is_deleted_as_node_deletes_it() {
    let g = golden("delete_errors");
    let tmp = TempDir::new("delete-errors-");
    let root = tmp.str().replace('/', "\\");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);
    for (i, case) in cases.iter().enumerate() {
        let (call, setup) = (case["call"].as_str().unwrap(), case["setup"].as_str().unwrap());
        let dir = Path::new(&root).join(format!("c{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let target = match call {
            "clearInputDelayRequest" => "input-delay.json",
            "clearRoomRequest" => "join-room.json",
            "deletePlayKeyFile" => "user.json",
            "keepCrashLog" => {
                std::fs::write(dir.join("dolphin.log"), "run").unwrap();
                std::fs::write(dir.join("crash-2026-10-11-141105.log"), "b").unwrap();
                std::fs::write(dir.join("crash-2026-10-11-141205.log"), "c").unwrap();
                "crash-2026-10-11-141005.log"
            }
            other => panic!("no call {other}"),
        };
        let file = dir.join(target);
        std::fs::write(&file, "old").unwrap();
        let mut held = Vec::new();
        if setup == "read-only" {
            let mut permissions = std::fs::metadata(&file).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(&file, permissions).unwrap();
        } else {
            held.push(hold(&file, if setup == "held" { "rw" } else { "rwd" }));
        }
        let d = dir.to_string_lossy().into_owned();
        let answer: Result<Value, (String, Value)> = match call {
            "clearInputDelayRequest" => {
                clear_input_delay_request(&d).await;
                Ok(Value::Null)
            }
            "clearRoomRequest" => Ok(json!(clear_room_request(&d, None).await)),
            "deletePlayKeyFile" => delete_play_key_file(&KeyOnly(file.to_string_lossy().into_owned()))
                .await
                .map(|()| Value::Null)
                .map_err(|err| (err.js_string(), err.code.map_or(Value::Null, |c| json!(c)))),
            "keepCrashLog" => {
                let now = Some(Local.with_ymd_and_hms(2026, 10, 11, 14, 13, 5).unwrap());
                try_keep_crash_log(&d, now)
                    .await
                    .map(|kept| kept.map_or(Value::Null, |k| json!(k.replace(&root, "<tmp>"))))
                    .map_err(|err| (format!("Error: {}", err.message), json!(err.code)))
            }
            _ => unreachable!(),
        };
        let mut got = Map::new();
        got.insert("call".into(), json!(call));
        got.insert("setup".into(), json!(setup));
        match answer {
            Ok(result) => {
                got.insert("result".into(), result);
            }
            Err((error, code)) => {
                got.insert("error".into(), json!(error.replace(&root, "<tmp>")));
                got.insert("code".into(), code);
            }
        }
        got.insert("whileHeld".into(), json!(listing(&dir, &root)));
        for child in held {
            release(child);
        }
        got.insert("after".into(), json!(listing(&dir, &root)));
        writable(&dir);
        assert_json(&Value::Object(got), case, format!("case {i} ({call}, {setup})"));
    }
}
