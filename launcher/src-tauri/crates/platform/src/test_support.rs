//! For this crate's tests: scratch folders under the build's own folder (never the profile folders).

use std::path::PathBuf;

/// An empty folder for one test, made new each time.
pub fn scratch(name: &str) -> PathBuf {
    let base = match std::env::var_os("CARGO_TARGET_TMPDIR") {
        Some(dir) => PathBuf::from(dir),
        None => {
            // Unit tests have no CARGO_TARGET_TMPDIR: the target folder's own tmp, found from the test binary.
            let exe = std::env::current_exe().expect("the test binary's path");
            let target = exe.ancestors().find(|p| p.file_name().is_some_and(|n| n == "debug" || n == "release"));
            target.and_then(|p| p.parent()).map(|p| p.join("tmp")).unwrap_or_else(std::env::temp_dir)
        }
    };
    let dir = base.join("ppo-platform").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}
