//! Whether a folder is inside another.

use crate::node_path;

// Taken from: https://stackoverflow.com/questions/37521893/determine-if-a-path-is-subdirectory-of-another-in-node-js
/// Whether `dir` is inside `parent` (not `parent` itself), by Node's `path.relative` of the system
/// the launcher runs on: Windows paths compare without case, relative ones are taken from the
/// process's current folder.
pub fn is_subdirectory(parent: &str, dir: &str) -> bool {
    let relative = node_path::relative(parent, dir);
    !relative.is_empty() && !relative.starts_with("..") && !node_path::is_absolute(&relative)
}

/// [`is_subdirectory`] for Windows paths on any system (`path.win32`), with the current folder given.
pub fn is_subdirectory_win32(parent: &str, dir: &str, cwd: &str, drive_cwd: &dyn Fn(&str) -> Option<String>) -> bool {
    let relative = node_path::win32::relative(parent, dir, cwd, drive_cwd);
    !relative.is_empty() && !relative.starts_with("..") && !node_path::win32::is_absolute(&relative)
}

/// [`is_subdirectory`] for POSIX paths on any system (`path.posix`), with the current folder given.
pub fn is_subdirectory_posix(parent: &str, dir: &str, cwd: &str) -> bool {
    let relative = node_path::posix::relative(parent, dir, cwd);
    !relative.is_empty() && !relative.starts_with("..") && !node_path::posix::is_absolute(&relative)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node_path::{posix, win32};
    use serde_json::Value;

    /// tests/golden/is_subdirectory.json: Node's path.win32 and path.posix answers (resolve,
    /// relative, isAbsolute) and isSubdirectory's on them, for the same pairs of paths.
    #[test]
    fn golden_is_subdirectory() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/is_subdirectory.json")).unwrap();
        let win_cwd = golden["cwd"][0]["win32"].as_str().unwrap();
        let posix_cwd = golden["cwd"][0]["posix"].as_str().unwrap();
        let none = |_: &str| None;
        let pairs = golden["pairs"].as_array().unwrap();
        let mut inside = 0;
        for case in pairs {
            let parent = case["parent"].as_str().unwrap();
            let dir = case["dir"].as_str().unwrap();
            let w = &case["win32"];
            assert_eq!(win32::resolve(&[parent], win_cwd, &none), w["resolve"].as_str().unwrap(), "win32 resolve {case}");
            assert_eq!(win32::relative(parent, dir, win_cwd, &none), w["relative"].as_str().unwrap(), "win32 {case}");
            assert_eq!(win32::is_absolute(dir), w["isAbsolute"].as_bool().unwrap(), "win32 isAbsolute {case}");
            let is_sub = is_subdirectory_win32(parent, dir, win_cwd, &none);
            assert_eq!(is_sub, w["isSubdirectory"].as_bool().unwrap(), "win32 {case}");
            inside += usize::from(is_sub);
            let p = &case["posix"];
            assert_eq!(posix::resolve(&[parent], posix_cwd), p["resolve"].as_str().unwrap(), "posix resolve {case}");
            assert_eq!(posix::relative(parent, dir, posix_cwd), p["relative"].as_str().unwrap(), "posix {case}");
            assert_eq!(posix::is_absolute(dir), p["isAbsolute"].as_bool().unwrap(), "posix isAbsolute {case}");
            let is_sub = is_subdirectory_posix(parent, dir, posix_cwd);
            assert_eq!(is_sub, p["isSubdirectory"].as_bool().unwrap(), "posix {case}");
            inside += usize::from(is_sub);
        }
        assert!(pairs.len() >= 3000, "{} pairs", pairs.len());
        assert!(inside >= 300, "{inside} subdirectories among them");
    }

    /// The function itself: this system's paths, the process's own folder.
    #[test]
    fn uses_the_paths_of_the_system_it_runs_on() {
        if cfg!(windows) {
            assert!(is_subdirectory("C:\\Games\\Brawl Online", "c:\\games\\brawl online\\Replays"));
            assert!(!is_subdirectory("C:\\Games\\Brawl Online", "C:\\Games\\Brawl Online"));
            assert!(!is_subdirectory("C:\\Games\\Brawl Online", "C:\\Games"));
            assert!(!is_subdirectory("C:\\Games", "D:\\Games\\a"));
            assert!(is_subdirectory("a", "a\\b"));
            assert!(!is_subdirectory("a\\b", "a"));
        } else {
            assert!(is_subdirectory("/games/brawl", "/games/brawl/replays"));
            assert!(!is_subdirectory("/games/brawl", "/games/Brawl/replays"));
            assert!(!is_subdirectory("/games/brawl", "/games/brawl"));
            assert!(is_subdirectory("a", "a/b"));
            assert!(!is_subdirectory("a/b", "a"));
        }
    }
}
