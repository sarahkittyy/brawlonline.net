//! macOS: the user's folders as Chromium asks for them (base/base_paths_mac.mm,
//! base/files/file_util_apple.mm, chrome/common/chrome_paths_mac.mm). Chromium asks Foundation
//! (`NSSearchPathForDirectoriesInDomains`, `NSHomeDirectory`, `NSTemporaryDirectory`); for a launcher
//! that is not sandboxed those answers are the fixed folders under the home folder written here.
//!
//! Not compared with a running program on a Mac (see the [`super`] docs).

use super::SystemPaths;
use std::path::{Path, PathBuf};

/// The folders under `home`, with `temp` and `exe` as given.
pub fn system_paths_for(home: &Path, temp: PathBuf, exe: PathBuf) -> SystemPaths {
    SystemPaths {
        home: home.to_path_buf(),
        // NSApplicationSupportDirectory
        app_data: home.join("Library").join("Application Support"),
        temp,
        desktop: home.join("Desktop"),
        documents: home.join("Documents"),
        downloads: home.join("Downloads"),
        // NSMoviesDirectory
        videos: home.join("Movies"),
        exe,
    }
}

#[cfg(target_os = "macos")]
pub fn system_paths() -> SystemPaths {
    // NSHomeDirectory: CFFIXED_USER_HOME when set, else the user database's folder.
    let home = std::env::var_os("CFFIXED_USER_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(super::passwd_home)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    system_paths_for(&home, temp_dir(), std::env::current_exe().unwrap_or_default())
}

/// base::GetTempDir on macOS: MAC_CHROMIUM_TMPDIR, else NSTemporaryDirectory (the user's temporary
/// folder from confstr, with its closing "/").
#[cfg(target_os = "macos")]
fn temp_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MAC_CHROMIUM_TMPDIR") {
        return PathBuf::from(dir);
    }
    let mut buffer = [0 as libc::c_char; 1024];
    // SAFETY: confstr writes at most the length it is given and answers the length it needed.
    let needed = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buffer.as_mut_ptr(), buffer.len()) };
    if needed > 0 && needed <= buffer.len() {
        // SAFETY: confstr wrote a NUL-terminated string.
        let text = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy().into_owned();
        return PathBuf::from(text);
    }
    match std::env::var("TMPDIR") {
        Ok(dir) if dir.ends_with('/') => PathBuf::from(dir),
        Ok(dir) => PathBuf::from(format!("{dir}/")),
        Err(_) => PathBuf::from("/tmp/"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_are_the_fixed_ones_under_home() {
        let home = Path::new("/Users/someone");
        let paths = system_paths_for(home, PathBuf::from("/var/folders/ab/T/"), PathBuf::from("/Applications/Brawl Online.app/Contents/MacOS/Brawl Online"));
        assert_eq!(paths.app_data, home.join("Library").join("Application Support"));
        assert_eq!(paths.desktop, home.join("Desktop"));
        assert_eq!(paths.documents, home.join("Documents"));
        assert_eq!(paths.downloads, home.join("Downloads"));
        assert_eq!(paths.videos, home.join("Movies"));
        assert_eq!(paths.home, home);
    }
}
