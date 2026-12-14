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

/// Reads a golden file of tests/golden.
pub fn golden(name: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// A JSON value as text or null.
pub fn opt_str(v: &serde_json::Value) -> Option<&str> {
    v.as_str()
}

pub fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}
