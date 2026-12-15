//! The golden files of this crate: what the launcher's TypeScript answered (each `<name>.json` or
//! `<name>.json.gz` here was printed by `<name>.golden.ts`, run as its first lines say), which
//! this crate must answer too. A test binary of its own: some of these tests stop the clock.

#[path = "../ported/support.rs"]
mod support;
#[path = "../ported/zip.rs"]
mod zip;

mod brawl_save;
mod delete_errors;
mod install_trees;
mod paths;
mod pplus_cards;
mod pplus_release;
mod pplus_versions;
mod remote_zip;
mod sd_cards;
mod small_files;
mod stand;

/// The golden files were made by running the TypeScript on Windows. An expected step that holds
/// Windows' answer, not this system's, is not compared on macOS and Linux, and its name is printed
/// (UNIX_BUILD.md): a path with Windows' separator after a masked folder (`<root>\\x`) or a drive
/// (`C:\\x`); the disk space message's drive (`<drive>`, where other systems name the folder's
/// disk); and on macOS the chunked copy's progress in 8 MiB steps (Windows cannot clone a file,
/// APFS clones it and reports it done at once).
pub fn windows_answer(expected: &serde_json::Value) -> bool {
    if cfg!(windows) {
        return false;
    }
    let text = expected.to_string();
    let windows = text.contains(">\\\\")
        || text.contains("%\\\\")
        || text.contains(":\\\\")
        || text.contains("<drive>")
        || (cfg!(target_os = "macos") && text.contains("[8388608,"));
    if windows {
        eprintln!("not compared on this system (Windows' answer): {}", expected["name"]);
    }
    windows
}

/// A golden file of this folder that is gzipped, parsed.
pub fn golden_gz(name: &str) -> serde_json::Value {
    use std::io::Read;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display())))
        .read_to_string(&mut text)
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A golden file of this folder, parsed.
#[allow(dead_code)]
pub fn golden(name: &str) -> serde_json::Value {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()))).unwrap()
}

/// `Buffer.from(text, "base64")`.
pub fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0u32);
    for v in text.bytes().filter_map(value) {
        bits = (bits << 6) | v;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// A number as JSON.stringify writes it: whole numbers without a fraction.
pub fn js_number(n: f64) -> serde_json::Value {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        serde_json::json!(n as i64)
    } else {
        serde_json::json!(n)
    }
}

/// JSON with every number as JSON.stringify writes it (5, not 5.0), so f64 answers compare.
pub fn whole_numbers(v: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match v {
        Value::Number(n) => n.as_f64().map(js_number).unwrap_or(Value::Number(n)),
        Value::Array(a) => Value::Array(a.into_iter().map(whole_numbers).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, whole_numbers(v))).collect()),
        other => other,
    }
}

/// Held by the tests that fix the crate's clock or capture the log (one of each for the process,
/// and the tests of this binary run at once).
pub static CLOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
