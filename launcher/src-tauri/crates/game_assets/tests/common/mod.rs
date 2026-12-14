//! For this crate's tests: scratch folders, the golden files, and the launcher's own Electron.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new empty folder under the system's temporary one (`fs.mkdtemp(path.join(os.tmpdir(), prefix))`),
/// deleted when the test ends.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let name = format!("{prefix}{}-{}-{nanos:x}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        // Without the short (8.3) names a temporary folder's path can have on Windows.
        let dir = std::env::temp_dir().canonicalize().unwrap().join(name);
        let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\").to_string());
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The folder's path as text.
    pub fn dir(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// `path.join(dir, ...parts)`.
    pub fn path(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dir()];
        all.extend(parts.iter().map(|p| p.to_string()));
        join(&all.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    ppo_brawl_assets::node_path::join(parts)
}

/// `tests/golden/<name>.json`, made from the TypeScript by the script beside it.
pub fn golden(name: &str) -> serde_json::Value {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", file.display()))
}

/// The launcher's own Electron, to ask Node what it does (skipped where it is not installed).
pub fn electron() -> Option<PathBuf> {
    let launcher = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
    let exe = launcher.join("node_modules").join("electron").join("dist").join(if cfg!(windows) {
        "electron.exe"
    } else if cfg!(target_os = "macos") {
        "Electron.app/Contents/MacOS/Electron"
    } else {
        "electron"
    });
    exe.exists().then_some(exe)
}
