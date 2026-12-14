//! The golden files of this crate: what the launcher's TypeScript answered (each `<name>.json` or
//! `<name>.json.gz` here was printed by `<name>.golden.ts`, run as its first lines say), which
//! this crate must answer too. A test binary of its own: some of these tests stop the clock.

#[path = "../ported/support.rs"]
mod support;
#[path = "../ported/zip.rs"]
mod zip;

mod install_trees;
mod remote_zip;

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
