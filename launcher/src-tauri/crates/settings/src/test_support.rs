//! For this crate's tests: scratch folders under the build's own folder (never the profile folders).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// The log's sink is one for the whole process (`ppo_core::log::capture`): a test that reads what
/// was logged holds this meanwhile.
pub fn log_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// An empty folder for one test, made new each time.
pub fn scratch(name: &str) -> PathBuf {
    // Unit tests have no CARGO_TARGET_TMPDIR: the target folder's own tmp, found from the test binary.
    let exe = std::env::current_exe().expect("the test binary's path");
    let target = exe.ancestors().find(|p| p.file_name().is_some_and(|n| n == "debug" || n == "release"));
    let base = target.and_then(|p| p.parent()).map(|p| p.join("tmp")).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("ppo-settings").join(format!("{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    real_path(&dir)
}

/// The folder without a link on its way (the build's folder may be behind one): a save's error names the real path.
fn real_path(dir: &std::path::Path) -> PathBuf {
    let real = dir.canonicalize().expect("the scratch folder's real path");
    // Windows gives it in its `\\?\` form, which the app does not show.
    real.to_str().and_then(|p| p.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(real)
}

/// The golden file `tests/golden/<name>` (gzipped when its name ends in ".gz"), read as JSON.
pub fn golden(name: &str) -> serde_json::Value {
    use std::io::Read;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let mut text = String::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    } else {
        text = String::from_utf8(bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}
