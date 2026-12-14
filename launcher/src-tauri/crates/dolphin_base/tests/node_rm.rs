//! ppo-common's Node-style deletes (`node_fs::rm`, `unlink_path`, `rmdir_path`) against the
//! launcher's Node: the golden file of tests/golden/node_rm.golden.ts, 112 calls of fs.promises.rm
//! (five sets of options), fs.rm's callback, fs.promises.unlink and fs.promises.rmdir on a file, a
//! read-only file, a file the stand-in `ppo-file-holder` holds open with and without
//! FILE_SHARE_DELETE, folders with files (with a read-only file, a held file each way, a junction
//! out of it), an empty folder, a missing path, a link to a file, a link to a folder and a
//! junction. Compared: the answer or `String(err)`, code, syscall and path; the folder while the
//! file is held and after the holder has closed it.

#[path = "port/support.rs"]
#[allow(dead_code)]
mod support;

use support::{assert_json, golden, TempDir};
use ppo_common::node_error::{code_of, NodeError};
use ppo_common::node_fs::{rm, rmdir_path, unlink_path, RmOptions};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

fn scrub(text: &str, root: &str) -> String {
    text.replace(root, "<tmp>")
}

/// `String(err)` of Node's error: a SystemError writes its code in brackets.
fn js_string(err: &NodeError) -> String {
    if err.code.starts_with("ERR_") {
        format!("SystemError [{}]: {}", err.code, err.message)
    } else {
        format!("Error: {}", err.message)
    }
}

/// The golden script's `listing`.
fn listing(dir: &Path, prefix: &str, root: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        // Node's lstatSync: libuv opens the path for its attributes, which a file pending deletion
        // refuses (EPERM); Rust's symlink_metadata can answer it from the folder's listing.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_READ_ATTRIBUTES; FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT.
            let opened =
                std::fs::OpenOptions::new().access_mode(0x80).share_mode(7).custom_flags(0x0200_0000 | 0x0020_0000).open(&p);
            if let Err(err) = opened {
                out.push(format!("{prefix}{name} ({})", code_of(&err)));
                continue;
            }
        }
        let meta = match std::fs::symlink_metadata(&p) {
            Ok(meta) => meta,
            Err(err) => {
                out.push(format!("{prefix}{name} ({})", code_of(&err)));
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            out.push(format!("{prefix}{name} ->"));
        } else if meta.is_dir() {
            out.push(format!("{prefix}{name}/"));
            out.extend(listing(&p, &format!("{prefix}{name}/"), root));
        } else {
            let text: String = std::fs::read(&p).unwrap().iter().map(|&b| char::from(b)).collect();
            let read_only = if meta.permissions().readonly() { " (read-only)" } else { "" };
            out.push(scrub(&format!("{prefix}{name}: {text}{read_only}"), root));
        }
    }
    out
}

fn writable(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries {
        let p = entry.unwrap().path();
        let meta = std::fs::symlink_metadata(&p).unwrap();
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            writable(&p);
        } else {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            std::fs::set_permissions(&p, permissions).unwrap();
        }
    }
}

/// The stand-in holding `file` open; answers once it says it holds it (it reads its standard
/// input until it ends, so it ends when the test does).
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

#[cfg(windows)]
fn junction(target: &Path, link: &Path) {
    let status = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).stdout(Stdio::null()).status().unwrap();
    assert!(status.success());
}

/// The golden script's `prepare`: the path to delete is `c/t`.
#[cfg(windows)]
fn prepare(c: &Path, setup: &str) -> Vec<Child> {
    let t = c.join("t");
    let outside = c.join("outside");
    std::fs::create_dir_all(c).unwrap();
    let make_outside = || {
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), "keep").unwrap();
    };
    let read_only = |p: &Path| {
        let mut permissions = std::fs::metadata(p).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(p, permissions).unwrap();
    };
    let mut held = Vec::new();
    match setup {
        "file" => std::fs::write(&t, "f").unwrap(),
        "read-only file" => {
            std::fs::write(&t, "r").unwrap();
            read_only(&t);
        }
        "held file" | "held file shared for delete" => {
            std::fs::write(&t, "h").unwrap();
            held.push(hold(&t, if setup == "held file" { "rw" } else { "rwd" }));
        }
        "folder with files" => {
            std::fs::create_dir_all(t.join("sub")).unwrap();
            std::fs::write(t.join("a.txt"), "a").unwrap();
            std::fs::write(t.join("sub").join("b.txt"), "b").unwrap();
        }
        "folder with a read-only file" => {
            std::fs::create_dir_all(t.join("sub")).unwrap();
            std::fs::write(t.join("sub").join("r.txt"), "r").unwrap();
            read_only(&t.join("sub").join("r.txt"));
        }
        "folder with a held file" | "folder with a held file shared for delete" => {
            std::fs::create_dir_all(t.join("sub")).unwrap();
            let h = t.join("sub").join("h.txt");
            std::fs::write(&h, "h").unwrap();
            held.push(hold(&h, if setup == "folder with a held file" { "rw" } else { "rwd" }));
        }
        "folder with a junction" => {
            make_outside();
            std::fs::create_dir_all(t.join("sub")).unwrap();
            junction(&outside, &t.join("sub").join("j"));
        }
        "empty folder" => std::fs::create_dir(&t).unwrap(),
        "missing" => {}
        "file link" => {
            make_outside();
            std::os::windows::fs::symlink_file(outside.join("keep.txt"), &t).unwrap();
        }
        "folder link" => {
            make_outside();
            std::os::windows::fs::symlink_dir(&outside, &t).unwrap();
        }
        "junction" => {
            make_outside();
            junction(&outside, &t);
        }
        other => panic!("no setup {other}"),
    }
    held
}

fn options_of(case: &Value) -> RmOptions {
    let mut options = RmOptions::default();
    if let Some(given) = case.get("options") {
        options.recursive = given["recursive"] == true;
        options.force = given["force"] == true;
        if let Some(n) = given["maxRetries"].as_u64() {
            options.max_retries = n as u32;
        }
        if let Some(n) = given["retryDelay"].as_u64() {
            options.retry_delay = n as u32;
        }
    }
    options
}

#[cfg(windows)]
#[tokio::test]
async fn golden_deletes_are_nodes() {
    let g = golden("node_rm");
    let tmp = TempDir::new("node-rm-");
    let root = tmp.str().replace('/', "\\");
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 112);
    for (i, case) in cases.iter().enumerate() {
        let c = Path::new(&root).join(format!("c{i}"));
        let held = prepare(&c, case["setup"].as_str().unwrap());
        let t = c.join("t");
        let result = match case["call"].as_str().unwrap() {
            "rm" | "rm callback" => rm(&t, options_of(case)).await,
            "unlink" => unlink_path(&t).await,
            "rmdir" => rmdir_path(&t).await,
            other => panic!("no call {other}"),
        };
        let mut got = Map::new();
        got.insert("setup".into(), case["setup"].clone());
        got.insert("call".into(), case["call"].clone());
        if let Some(options) = case.get("options") {
            got.insert("options".into(), options.clone());
        }
        match result {
            Ok(()) => {
                got.insert("result".into(), Value::Null);
            }
            Err(err) => {
                got.insert("error".into(), json!(scrub(&js_string(&err), &root)));
                got.insert("code".into(), json!(err.code));
                got.insert("syscall".into(), json!(err.syscall));
                got.insert("path".into(), json!(err.path.as_deref().map(|p| scrub(p, &root))));
            }
        }
        got.insert("whileHeld".into(), json!(listing(&c, "", &root)));
        for child in held {
            release(child);
        }
        got.insert("after".into(), json!(listing(&c, "", &root)));
        writable(&c);
        assert_json(&Value::Object(got), case, format!("case {i} ({} {} {})", case["setup"], case["call"], case.get("options").unwrap_or(&Value::Null)));
    }
}
