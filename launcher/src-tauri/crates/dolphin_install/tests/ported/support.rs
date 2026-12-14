//! What the ported tests share: scratch folders (`fs.mkdtempSync(path.join(os.tmpdir(), ...))`).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A scratch folder that is deleted when dropped.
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

    /// The folder as text.
    pub fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// `path.join(dir, ...parts)`.
    pub fn join(&self, parts: &[&str]) -> String {
        let mut all = vec![self.str()];
        all.extend(parts.iter().map(|p| (*p).to_owned()));
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        ppo_dolphin_base::node_path::join(&refs)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    ppo_dolphin_base::node_path::join(parts)
}

/// `path.resolve(...parts)`.
pub fn resolve(parts: &[&str]) -> String {
    ppo_dolphin_base::node_path::resolve(parts)
}

/// `fs.writeFileSync(file, data)` with its folders made first.
pub fn write(file: &str, data: impl AsRef<[u8]>) {
    if let Some(parent) = Path::new(file).parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(file, data).unwrap();
}

pub fn exists(file: &str) -> bool {
    Path::new(file).exists()
}

pub fn read(file: &str) -> Vec<u8> {
    std::fs::read(file).unwrap()
}

pub fn read_text(file: &str) -> String {
    std::fs::read_to_string(file).unwrap()
}

/// `fs.readdirSync(dir).sort()`.
pub fn names(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    names
}
