//! What the tests share: scratch folders and SD card images made from a list of files.
#![allow(dead_code)]

pub mod gc;
pub mod save;
pub mod wad;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A scratch folder (`mkdtemp(path.join(os.tmpdir(), prefix))`), deleted when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> TempDir {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::var_os("PPO_TEST_SCRATCH").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!("{prefix}{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// `path.join(dir, ...parts)`.
    pub fn join(&self, parts: &[&str]) -> String {
        let mut all = vec![self.str()];
        all.extend(parts.iter().map(|p| (*p).to_owned()));
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        ppo_common::node_path::join(&refs)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `makeEmptyFat32Image` and the files written into it with `Fat32Volume.writeFile`.
pub fn make_card(image: &str, files: &[(&str, Vec<u8>)]) {
    make_empty_fat32_image(image, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open_with(image, true).unwrap();
    for (p, data) in files {
        vol.write_file(p, data).unwrap();
    }
    vol.close().unwrap();
}

/// A card from a golden file's `{ path: [size, seed] }`, in the object's order.
pub fn make_card_from_spec(image: &str, spec: &serde_json::Value) {
    let files: Vec<(String, Vec<u8>)> = spec
        .as_object()
        .unwrap()
        .iter()
        .map(|(p, v)| (p.clone(), pattern(v[0].as_u64().unwrap() as usize, v[1].as_u64().unwrap() as u32)))
        .collect();
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (p.as_str(), d.clone())).collect();
    make_card(image, &refs);
}

/// Reads a golden file of tests/golden (lone surrogates as U+FFFD, as `golden_gz`).
pub fn golden(name: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    serde_json::from_str(&lone_surrogates_to_replacement(&std::fs::read_to_string(&path).unwrap())).unwrap()
}

/// Reads a gzipped golden file of tests/golden (`<name>.json.gz`).
pub fn golden_gz(name: &str) -> serde_json::Value {
    use std::io::Read;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_string(&mut text).unwrap();
    serde_json::from_str(&lone_surrogates_to_replacement(&text)).unwrap()
}

/// JSON.stringify writes a lone surrogate as `\udXXX`; a Rust string cannot hold one, and the
/// crate's string functions (ppo_common::js::slice) give U+FFFD in its place, so the golden text
/// is read with the same.
fn lone_surrogates_to_replacement(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut last = 0;
    while i + 6 <= b.len() {
        if b[i] == b'\\' {
            let is_surrogate = (b[i + 1] == b'u')
                && b[i + 2].eq_ignore_ascii_case(&b'd')
                && matches!(b[i + 3].to_ascii_lowercase(), b'8'..=b'9' | b'a'..=b'f');
            if is_surrogate {
                out.push_str(&text[last..i]);
                out.push_str("\\ufffd");
                i += 6;
                last = i;
            } else {
                i += 2;
            }
        } else {
            i += 1;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// A JSON value as text or null.
pub fn opt_str(v: &serde_json::Value) -> Option<&str> {
    v.as_str()
}

pub fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}
