//! delete_errors.json: clearTemplateSeededSaves when a file of a build's store is read-only or
//! another program holds it open (with and without FILE_SHARE_DELETE). Its `rm(store, { recursive:
//! true, force: true })` is libuv's (ppo-common's `node_fs::rm_blocking`): the read-only file is
//! deleted, a held one fails the clean-up with EBUSY or, held shared for delete, is left pending and
//! fails it with ENOTEMPTY. The golden script's holder is ppo-dolphin-base's stand-in program; here
//! the test holds the file itself with the same share mode (Windows sees another handle either way).

use crate::common::{golden, TempDir};
use ppo_dolphin_mods::template_saves::clear_template_seeded_saves_sync;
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
        if name == ".pplus-template-saves-cleared" {
            out.push(format!("{prefix}{name}"));
            continue;
        }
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
#[test]
fn golden_a_held_or_read_only_save_file_is_deleted_as_node_deletes_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let g = golden("delete_errors.json");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    let tmp = TempDir::new("mods-delete-errors-");
    let root = tmp.str().replace('/', "\\");
    for (i, case) in cases.iter().enumerate() {
        let setup = case["setup"].as_str().unwrap();
        let user = Path::new(&root).join(format!("c{i}"));
        let save = user.join("Saves").join("0123456789abcdef").join("title").join("00010000").join("52534245").join("data");
        std::fs::create_dir_all(&save).unwrap();
        let file = save.join("banner.bin");
        std::fs::write(&file, "banner").unwrap();
        std::fs::write(save.join("rsbe.dat"), "save").unwrap();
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
        let logged = Mutex::new(Vec::new());
        let result = clear_template_seeded_saves_sync(&user.to_string_lossy(), &|m: &str| logged.lock().unwrap().push(m.to_owned()));
        let mut got = Map::new();
        got.insert("setup".into(), json!(setup));
        match result {
            Ok(cleared) => {
                got.insert("result".into(), json!(cleared));
            }
            Err(err) => {
                got.insert("error".into(), json!(format!("Error: {}", err.message).replace(&root, "<tmp>")));
                got.insert("code".into(), json!(err.code));
            }
        }
        got.insert("logged".into(), json!(*logged.lock().unwrap()));
        got.insert("whileHeld".into(), json!(listing(&user.join("Saves"), "")));
        drop(held);
        got.insert("after".into(), json!(listing(&user.join("Saves"), "")));
        let got = Value::Object(got);
        assert!(ppo_common::testing::same_json(&got, case), "case {i} ({setup})\n  got  {got}\n  want {case}");
        // The read-only file left behind is made writable for the scratch folder's delete.
        let _ = ppo_common::node_fs::rm_blocking(&user, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() });
    }
}
