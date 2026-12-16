//! ppo-common's `node_fs::rm_sync`, `unlink_sync`, `rmdir_sync`, `copy_file`, `copy_file_sync` and
//! `write_file_atomic` against Node 20's recorded answers (tests/golden/node_fs_calls.json):
//! fs.rmSync (five sets of options), fs.unlinkSync and
//! fs.rmdirSync on 14 kinds of path (a read-only file, a file another program holds open with and
//! without FILE_SHARE_DELETE, folders with such files, links and junctions); fs.promises.copyFile
//! and fs.copyFileSync onto 7 kinds of target, from a missing file and onto itself; the real
//! write-file-atomic 3.0.3 onto the same 7 targets. Compared: the answer or `String(err)`, code,
//! syscall, path and dest; the folder while the file is held and after it is let go.
//!
//! When the golden file was recorded, ppo-dolphin-base's stand-in program held the file; here the test holds the file
//! itself with the same share mode (Windows sees another handle either way).

#![cfg(windows)]

use ppo_common::node_error::{code_of, NodeError};
use ppo_common::node_fs::{copy_file, copy_file_sync, rm_sync, rmdir_sync, unlink_sync, RmOptions};
use ppo_common::write_file_atomic::write_file_atomic;
use serde_json::{json, Map, Value};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/node_fs_calls.json")).unwrap()
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        writable(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch() -> Scratch {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!("ppo-node-fs-calls-{}-{nanos:x}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Its long name: a GitHub runner's TEMP is a short (8.3) one, C:\Users\RUNNER~1\..., while
    // write-file-atomic reports the path it resolved (C:\Users\runneradmin\...), which `<tmp>`
    // would not mask.
    let long = std::fs::canonicalize(&dir).unwrap();
    let long = long.to_string_lossy();
    Scratch(PathBuf::from(long.strip_prefix(r"\\?\").unwrap_or(&long)))
}

/// As the golden file is masked: the scratch folder as `<tmp>`, write-file-atomic's number as `<n>`.
fn scrub(text: &str, root: &str) -> String {
    let text = text.replace(root, "<tmp>");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find('.') {
        let before = &rest[..at];
        let after = &rest[at + 1..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && (before.ends_with('t') || before.ends_with("Settings")) {
            out.push_str(before);
            out.push_str(".<n>");
            rest = &after[digits..];
        } else {
            out.push_str(before);
            out.push('.');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// `String(err)` of Node's error: a SystemError writes its code in brackets.
fn js_string(err: &NodeError) -> String {
    if err.code.starts_with("ERR_") {
        format!("SystemError [{}]: {}", err.code, err.message)
    } else {
        format!("Error: {}", err.message)
    }
}

/// A folder's listing, as the golden file has it.
fn listing(dir: &Path, prefix: &str, root: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let p = dir.join(&name);
        // Node's lstatSync: libuv opens the path for its attributes, which a file pending deletion
        // refuses (EPERM); Rust's symlink_metadata can answer it from the folder's listing.
        {
            use std::os::windows::fs::OpenOptionsExt;
            let opened =
                std::fs::OpenOptions::new().access_mode(0x80).share_mode(7).custom_flags(0x0200_0000 | 0x0020_0000).open(&p);
            if let Err(err) = opened {
                out.push(scrub(&format!("{prefix}{name} ({})", code_of(&err)), root));
                continue;
            }
        }
        let meta = std::fs::symlink_metadata(&p).unwrap();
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
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            writable(&p);
        } else {
            let mut permissions = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(&p, permissions);
        }
    }
}

/// Another handle on `file`, as ppo-file-holder opens it: reading, shared for reading and writing
/// (`rw`), and for deleting too (`rwd`).
fn hold(file: &Path, share: &str) -> File {
    use std::os::windows::fs::OpenOptionsExt;
    let mode = if share == "rw" { 1 | 2 } else { 1 | 2 | 4 };
    std::fs::OpenOptions::new().read(true).share_mode(mode).open(file).unwrap()
}

fn read_only(p: &Path) {
    let mut permissions = std::fs::metadata(p).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(p, permissions).unwrap();
}

fn junction(target: &Path, link: &Path) {
    let status = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).stdout(Stdio::null()).status().unwrap();
    assert!(status.success());
}

/// Sets up a delete case: the path to delete is `c/t`.
fn prepare_delete(c: &Path, setup: &str) -> Vec<File> {
    let t = c.join("t");
    let outside = c.join("outside");
    std::fs::create_dir_all(c).unwrap();
    let make_outside = || {
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), "keep").unwrap();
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

/// Sets up a copy case: the source `c/s`, the target `c/t` (or `c/missing/t`).
fn prepare_target(c: &Path, setup: &str) -> (PathBuf, Vec<File>) {
    std::fs::create_dir_all(c).unwrap();
    std::fs::write(c.join("s"), "source").unwrap();
    let t = c.join("t");
    let mut held = Vec::new();
    match setup {
        "nothing" => {}
        "file" => std::fs::write(&t, "old").unwrap(),
        "read-only file" => {
            std::fs::write(&t, "old").unwrap();
            read_only(&t);
        }
        "held file" | "held file shared for delete" => {
            std::fs::write(&t, "old").unwrap();
            held.push(hold(&t, if setup == "held file" { "rw" } else { "rwd" }));
        }
        "folder" => {
            std::fs::create_dir(&t).unwrap();
            std::fs::write(t.join("in.txt"), "in").unwrap();
        }
        "missing folder" => return (c.join("missing").join("t"), held),
        other => panic!("no setup {other}"),
    }
    (t, held)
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

/// The case as the golden file records it: its own keys, then the answer, then the folder.
fn record(case: &Value, keys: &[&str], result: Result<(), NodeError>, c: &Path, held: Vec<File>, root: &str) -> Value {
    let mut got = Map::new();
    for key in keys {
        if let Some(value) = case.get(*key) {
            got.insert((*key).into(), value.clone());
        }
    }
    match result {
        Ok(()) => {
            got.insert("result".into(), Value::Null);
        }
        Err(err) => {
            got.insert("error".into(), json!(scrub(&js_string(&err), root)));
            got.insert("code".into(), json!(err.code));
            got.insert("syscall".into(), json!(err.syscall));
            got.insert("path".into(), json!(err.path.as_deref().map(|p| scrub(p, root))));
            got.insert("dest".into(), json!(err.dest.as_deref().map(|p| scrub(p, root))));
        }
    }
    got.insert("whileHeld".into(), json!(listing(c, "", root)));
    drop(held);
    got.insert("after".into(), json!(listing(c, "", root)));
    writable(c);
    Value::Object(got)
}

#[tokio::test]
async fn golden_file_calls_are_nodes() {
    let g = golden();
    let tmp = scratch();
    let root = tmp.0.to_string_lossy().replace('/', "\\");
    let (deletes, copies, atomic) =
        (g["deletes"].as_array().unwrap(), g["copies"].as_array().unwrap(), g["atomic"].as_array().unwrap());
    assert_eq!((deletes.len(), copies.len(), atomic.len()), (98, 45, 21));
    let mut i = 0;
    for case in deletes {
        let c = Path::new(&root).join(format!("c{i}"));
        i += 1;
        let held = prepare_delete(&c, case["setup"].as_str().unwrap());
        let t = c.join("t");
        let result = match case["call"].as_str().unwrap() {
            "rmSync" => rm_sync(&t, options_of(case)),
            "unlinkSync" => unlink_sync(&t),
            "rmdirSync" => rmdir_sync(&t),
            other => panic!("no call {other}"),
        };
        let got = record(case, &["setup", "call", "options"], result, &c, held, &root);
        ppo_common::assert_json_eq!(got, *case, "{} {} {}", case["setup"], case["call"], case.get("options").unwrap_or(&Value::Null));
    }
    // Per target: its copies, then its atomic writes (the recorded order, so the folders' numbers match).
    let (mut copy_cases, mut atomic_cases) = (copies.iter(), atomic.iter());
    let setups = ["nothing", "file", "read-only file", "held file", "held file shared for delete", "folder", "missing folder"];
    for setup in setups {
        for _ in 0..5 {
            let case = copy_cases.next().unwrap();
            assert_eq!(case["setup"], setup);
            let c = Path::new(&root).join(format!("c{i}"));
            i += 1;
            let (t, held) = prepare_target(&c, setup);
            let mode = case["mode"].as_u64().unwrap() as u32;
            let result = if case["call"] == "copyFile" { copy_file(c.join("s"), &t, mode).await } else { copy_file_sync(&c.join("s"), &t, mode) };
            let got = record(case, &["setup", "call", "mode"], result, &c, held, &root);
            ppo_common::assert_json_eq!(got, *case, "{} {} {}", case["setup"], case["call"], case["mode"]);
        }
        for _ in 0..3 {
            let case = atomic_cases.next().unwrap();
            assert_eq!(case["setup"], setup);
            let c = Path::new(&root).join(format!("c{i}"));
            i += 1;
            let (t, held) = prepare_target(&c, setup);
            let data = case["data"].as_str().map(str::as_bytes);
            let sync = case["call"] == "writeFileAtomic.sync";
            let result = write_file_atomic(&t.to_string_lossy(), data, sync);
            let got = record(case, &["setup", "call", "data"], result, &c, held, &root);
            ppo_common::assert_json_eq!(got, *case, "{} {} {}", case["setup"], case["call"], case["data"]);
        }
    }
    // From a missing file, a file onto itself.
    for case in copy_cases {
        let c = Path::new(&root).join(format!("c{i}"));
        i += 1;
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("s"), "source").unwrap();
        let missing = case["setup"] == "missing source";
        let src = if missing { c.join("none") } else { c.join("s") };
        let t = if missing { c.join("t") } else { c.join("s") };
        let mode = case["mode"].as_u64().unwrap() as u32;
        let result = if case["call"] == "copyFile" { copy_file(&src, &t, mode).await } else { copy_file_sync(&src, &t, mode) };
        let got = record(case, &["setup", "call", "mode"], result, &c, Vec::new(), &root);
        ppo_common::assert_json_eq!(got, *case, "{} {} {}", case["setup"], case["call"], case["mode"]);
    }
}
