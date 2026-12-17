//! For the tests: scratch folders (`fs.mkdtemp(path.join(os.tmpdir(), prefix))`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new empty folder under the system's temporary one.
pub fn scratch(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!("emissary-{prefix}-{}-{}-{nanos:x}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    ppo_common::fs_stat::create_dir_all(&dir).unwrap();
    dir
}

/// A scratch folder deleted when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(prefix: &str) -> Self {
        Scratch(scratch(prefix))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    /// The folder as text.
    pub fn s(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
