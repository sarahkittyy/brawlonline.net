//! The golden files of this crate: what the launcher's TypeScript answered (each `<name>.json` or
//! `<name>.json.gz` here was made by `<name>.golden.ts`, run as its first lines say), which this
//! crate must answer too.

#[path = "../common/mod.rs"]
mod common;

mod blobs;
mod cards;
mod catalog;
mod endpoints;
mod games;

/// A golden file of this folder, parsed (gunzipped first when its name ends in `.gz`).
pub fn golden(name: &str) -> serde_json::Value {
    use std::io::Read;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let bytes = std::fs::read(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
    let mut text = String::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut text).unwrap();
    } else {
        text = String::from_utf8(bytes).unwrap();
    }
    serde_json::from_str(&text).unwrap()
}

/// Mismatches collected over many cases, shown together.
#[derive(Default)]
pub struct Diffs(Vec<String>);

impl Diffs {
    pub fn check(&mut self, case: &str, what: &str, got: &str, want: &str) {
        // The golden files were made by running the TypeScript on Windows: an answer that holds a path
        // with Windows' separator after a masked folder (`<dir>\\x`) is Windows' answer, not this
        // system's. On macOS and Linux such a case is let through when it differs, and printed
        // (UNIX_BUILD.md).
        if got != want && cfg!(not(windows)) && want.contains(">\\\\") {
            eprintln!("not compared on this system (Windows' answer): {case}: {what}");
            return;
        }
        if got != want {
            // Long texts: from a little before the first character that differs.
            let at = got.chars().zip(want.chars()).take_while(|(a, b)| a == b).count();
            let from = if got.chars().count().max(want.chars().count()) > 1500 { at.saturating_sub(300) } else { 0 };
            let tail = |s: &str| s.chars().skip(from).collect::<String>();
            let mark = if from > 0 { format!(" (from char {from})") } else { String::new() };
            self.0.push(format!("{case}: {what}{mark}\n   got: {}\n  want: {}", clip(&tail(got)), clip(&tail(want))));
        }
    }

    pub fn finish(self, total: usize) {
        if !self.0.is_empty() {
            let shown: Vec<&String> = self.0.iter().take(25).collect();
            panic!("{} of {total} differ:\n{}", self.0.len(), shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
        }
    }
}

fn clip(s: &str) -> String {
    if s.chars().count() > 1500 {
        format!("{}...", s.chars().take(1500).collect::<String>())
    } else {
        s.to_owned()
    }
}
