//! For the tests of how programs are started (this crate's and every crate that starts one): the
//! stand-in program `node_probe/main.rs` put where a real program would be, and what it saw made
//! comparable with what it saw when Node's own spawn started it (the recorded golden files). Never
//! used by the launcher itself.
//!
//! What the probe saw is kept but for what depends on the machine or the run: the scratch folder
//! and the working folder are `<dir>` and `<own>`, libuv's pipe names `\uv\<id>`; of the
//! environment block, in its order, the names the parent (the test, the recording) does not have, or
//! has with another value, with their values; the names of the variables libuv adds when they are
//! missing (`PATH`, `TEMP`, ...) in upper case; the probe's own (`PPO_PROBE...`); and whether every
//! name of the parent's is there (`parentAll`) and how many hidden `=` names are. A detached child
//! is in its parent's job (Node does not put it in its own), and a program a shell starts leaves
//! libuv's job silently (JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK) for the job its starter's starter
//! is in (cargo's, a script runner's): for those `outer_job` is set and their job is `parent's`.

use crate::fs_stat::PathStat as _;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// libuv's `required_vars`.
pub const REQUIRED: [&str; 11] =
    ["HOMEDRIVE", "HOMEPATH", "LOGONSERVER", "PATH", "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "WINDIR"];

/// The probe copied to `dest` (folders made), with its `<exe>.cfg` written from `config`.
pub fn install(probe: &Path, dest: &Path, config: &[(&str, &str)]) {
    if let Some(parent) = dest.parent() {
        crate::fs_stat::create_dir_all(parent).unwrap();
    }
    // (A probe that was just ended may still hold its file for a moment.)
    let mut tries = 0;
    while let Err(err) = std::fs::copy(probe, dest) {
        tries += 1;
        assert!(tries < 200, "{}: {err}", dest.display());
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let text: String = config.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    std::fs::write(cfg_path(dest), text).unwrap();
    let _ = std::fs::remove_file(seen_path(dest));
}

fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut p = exe.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

pub fn cfg_path(exe: &Path) -> PathBuf {
    with_suffix(exe, ".cfg")
}

pub fn seen_path(exe: &Path) -> PathBuf {
    with_suffix(exe, ".seen.json")
}

/// What the probe at `exe` wrote, taken away so that the next run writes anew (null when nothing).
pub fn take_seen(exe: &Path) -> Value {
    let path = seen_path(exe);
    let value = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Err(_) => Value::Null,
    };
    let _ = std::fs::remove_file(&path);
    value
}

/// Waits (at most a minute) for the probe at `exe` to have written what it saw.
pub async fn wait_seen(exe: &Path) {
    for _ in 0..2400 {
        if seen_path(exe).fs_exists() {
            // (written whole: give the write a moment to end)
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// The parent's environment as `process.env` has it (names Windows hides left out).
pub fn parent_env() -> Vec<(String, String)> {
    crate::node_spawn::process_env()
}

fn mask_text(s: &str, masks: &[(String, String)]) -> String {
    let mut s = s.to_owned();
    for (from, to) in masks {
        if !from.is_empty() {
            s = s.replace(from.as_str(), to);
        }
    }
    // \uv\<16 hex>-<digits> as \uv\<id>
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(at) = rest.find("\\uv\\") {
        out.push_str(&rest[..at + 4]);
        rest = &rest[at + 4..];
        let hex = rest.chars().take(16).filter(|c| c.is_ascii_digit() || ('A'..='F').contains(c)).count();
        if hex == 16 && rest.len() > 16 && rest[16..].starts_with('-') {
            let digits = rest[17..].chars().take_while(char::is_ascii_digit).count();
            if digits > 0 {
                out.push_str("<id>");
                rest = &rest[17 + digits..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn mask_value(v: &Value, masks: &[(String, String)]) -> Value {
    match v {
        Value::String(s) => Value::String(mask_text(s, masks)),
        Value::Array(a) => Value::Array(a.iter().map(|x| mask_value(x, masks)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), mask_value(x, masks))).collect()),
        other => other.clone(),
    }
}

/// What the probe saw, comparable (see the module's text). `masks`: texts to replace, in order
/// (the scratch folder as `<dir>` first, then the working folder as `<own>`).
pub fn normalize(seen: &Value, parent: &[(String, String)], masks: &[(String, String)], outer_job: bool) -> Value {
    if seen.is_null() {
        return Value::Null;
    }
    let mut out = Map::new();
    let upper = |s: &str| s.to_uppercase();
    for (key, value) in seen.as_object().unwrap() {
        if key != "env" {
            out.insert(key.clone(), mask_value(value, masks));
            continue;
        }
        let mut kept = Vec::new();
        let mut hidden = 0;
        let mut names = std::collections::HashSet::new();
        for entry in value.as_array().unwrap() {
            let name = entry[0].as_str().unwrap();
            let val = entry[1].as_str().unwrap_or("");
            if name.starts_with('=') {
                hidden += 1;
                continue;
            }
            let up = upper(name);
            names.insert(up.clone());
            let theirs = parent.iter().find(|(k, _)| upper(k) == up).map(|(_, v)| v.as_str());
            if up.starts_with("PPO_PROBE") || theirs != Some(val) {
                kept.push(json!([name, mask_text(val, masks)]));
            } else if REQUIRED.contains(&up.as_str()) {
                kept.push(json!([up]));
            }
        }
        let parent_all = parent.iter().all(|(k, _)| names.contains(&upper(k)));
        out.insert("env".to_owned(), Value::Array(kept));
        out.insert("parentAll".to_owned(), json!(parent_all));
        out.insert("hidden".to_owned(), json!(hidden));
    }
    if outer_job && out.contains_key("job") {
        out.insert("job".to_owned(), json!("parent's"));
    }
    Value::Object(out)
}
