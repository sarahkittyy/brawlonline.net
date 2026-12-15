//! delete_errors.json: clearProjectPlusRemoved (`rm(file, { force: true })`) when removed.json is
//! read-only or another program holds it open (with and without FILE_SHARE_DELETE), and
//! installDolphinOnWindows (`rm(Sys, { recursive: true, force: true })`) with a held file in Sys.
//! The deletes are libuv's (ppo-common's `node_fs::rm`): the read-only file is deleted, a held one
//! fails with EBUSY or, held shared for delete, is left pending (Sys's rmdir then fails with
//! ENOTEMPTY). The golden script's holder is ppo-dolphin-base's stand-in program; here the test
//! holds the file itself with the same share mode (Windows sees another handle either way).

use crate::golden;
use crate::support::TempDir;
use ppo_dolphin_install::pplus_release::clear_project_plus_removed;
use ppo_dolphin_install::windows::{install_dolphin_on_windows, InstallDolphinOnWindows};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Mutex;

/// The golden script's `listing`: a file pending deletion is one Node's lstat refuses (EPERM).
#[cfg(windows)]
fn listing(dir: &Path, prefix: &str) -> Vec<String> {
    use std::os::windows::fs::OpenOptionsExt;
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        // FILE_READ_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT.
        let opened = std::fs::OpenOptions::new().access_mode(0x80).share_mode(7).custom_flags(0x0200_0000 | 0x0020_0000).open(&p);
        if let Err(err) = opened {
            out.push(format!("{prefix}{name} ({})", ppo_common::node_error::code_of(&err)));
            continue;
        }
        let meta = std::fs::symlink_metadata(&p).unwrap();
        if meta.is_dir() {
            out.push(format!("{prefix}{name}/"));
            out.extend(listing(&p, &format!("{prefix}{name}/")));
        } else {
            let text: String = std::fs::read(&p).unwrap().iter().map(|&b| char::from(b)).collect();
            let read_only = if meta.permissions().readonly() { " (read-only)" } else { "" };
            out.push(format!("{prefix}{name}: {text}{read_only}"));
        }
    }
    out
}

#[cfg(windows)]
#[tokio::test]
async fn golden_a_held_or_read_only_file_is_deleted_as_node_deletes_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let g = golden("delete_errors.json");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 5);
    let tmp = TempDir::new("install-delete-errors-");
    let root = tmp.str().replace('/', "\\");
    for (i, case) in cases.iter().enumerate() {
        let (call, setup) = (case["call"].as_str().unwrap(), case["setup"].as_str().unwrap());
        let dir = Path::new(&root).join(format!("c{i}"));
        let file = if call == "clearProjectPlusRemoved" {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("other.txt"), "other").unwrap();
            dir.join("removed.json")
        } else {
            std::fs::create_dir_all(dir.join("Sys").join("GameSettings")).unwrap();
            std::fs::write(dir.join("Sys").join("a.txt"), "a").unwrap();
            dir.join("Sys").join("GameSettings").join("RSBE01.ini")
        };
        std::fs::write(&file, if call == "clearProjectPlusRemoved" { "{}\n" } else { "ini" }).unwrap();
        let mut held = None;
        if setup == "read-only" {
            let mut permissions = std::fs::metadata(&file).unwrap().permissions();
            permissions.set_readonly(true);
            std::fs::set_permissions(&file, permissions).unwrap();
        } else {
            // FILE_SHARE_READ | FILE_SHARE_WRITE, and FILE_SHARE_DELETE for "shared for delete".
            let share = if setup == "held" { 1 | 2 } else { 1 | 2 | 4 };
            held = Some(std::fs::OpenOptions::new().read(true).share_mode(share).open(&file).unwrap());
        }
        let dir_text = dir.to_string_lossy().into_owned();
        let logged = Mutex::new(Vec::<String>::new());
        let result = if call == "clearProjectPlusRemoved" {
            clear_project_plus_removed(&dir_text).await
        } else {
            let asset = dir.join("missing.zip").to_string_lossy().into_owned();
            let log = |m: String| logged.lock().unwrap().push(m.replace(&root, "<tmp>"));
            install_dolphin_on_windows(InstallDolphinOnWindows { asset_path: &asset, destination_folder: &dir_text, log: Some(&log) }).await
        };
        let mut got = Map::new();
        got.insert("call".into(), json!(call));
        got.insert("setup".into(), json!(setup));
        match result {
            Ok(()) => {
                got.insert("result".into(), Value::Null);
            }
            Err(err) => {
                got.insert("error".into(), json!(format!("Error: {}", err.message).replace(&root, "<tmp>")));
                got.insert("code".into(), json!(err.code));
            }
        }
        got.insert("logged".into(), json!(*logged.lock().unwrap()));
        got.insert("whileHeld".into(), json!(listing(&dir, "")));
        drop(held);
        got.insert("after".into(), json!(listing(&dir, "")));
        let got = Value::Object(got);
        assert!(ppo_common::testing::same_json(&got, case), "case {i} ({call}, {setup})\n  got  {got}\n  want {case}");
    }
}
