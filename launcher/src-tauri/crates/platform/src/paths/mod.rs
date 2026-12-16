//! The system folders the launcher uses (`app.getPath(name)`), as Chromium 132 computes them on each
//! system (base/base_paths_*.cc, chrome/common/chrome_paths_*.cc, and the app data folder of
//! Electron's shell/app/electron_main_delegate.cc), so the profile folder is where installed
//! launchers have always had it; and `process.resourcesPath`, `process.cwd()` and `os.homedir()`.
//!
//! The Linux and macOS rules are written from the source of Chromium 132, Electron 34 and GLib, and
//! have not been compared with a running program: Linux's XDG rules and `user-dirs.dirs`, macOS's
//! folders and its `temp` (taken from `confstr(_CS_DARWIN_USER_TEMP_DIR)` without the closing
//! slash). On Linux `documents` and `downloads` are the home folder itself when `user-dirs.dirs`
//! does not name them (only `desktop` falls back to `~/Desktop`, and `videos` to `~/Videos`).
//!
//! The rules of each system are plain functions over the environment ([`linux`], [`mac`]), so they
//! are tested on any system; what asks the system itself is in [`system_paths`].

pub mod linux;
pub mod mac;
#[cfg(windows)]
pub mod windows;

use std::path::{Path, PathBuf};

/// The system folders that do not depend on the app's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemPaths {
    pub home: PathBuf,
    pub app_data: PathBuf,
    pub temp: PathBuf,
    pub desktop: PathBuf,
    pub documents: PathBuf,
    pub downloads: PathBuf,
    pub videos: PathBuf,
    /// `app.getPath("exe")`: this process's executable.
    pub exe: PathBuf,
}

/// This system's folders, asked as Chromium asks them.
pub fn system_paths() -> SystemPaths {
    #[cfg(windows)]
    {
        windows::system_paths()
    }
    #[cfg(target_os = "macos")]
    {
        mac::system_paths()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let env = |name: &str| std::env::var(name).ok();
        let read = |path: &str| std::fs::read(path).ok();
        let exe = std::fs::read_link("/proc/self/exe").or_else(|_| std::env::current_exe()).unwrap_or_default();
        linux::system_paths(&env, &read, exe)
    }
}

/// `app.getPath("userData")` before anything sets it: `<appData>/<the app's name>`.
pub fn default_user_data(app_data: &Path, app_name: &str) -> PathBuf {
    app_data.join(app_name)
}

/// `app.getPath("logs")` before anything sets it: `~/Library/Logs/<the app's name>` on macOS,
/// `<userData>/logs` elsewhere.
pub fn default_logs(platform: ppo_core::Platform, home: &Path, user_data: &Path, app_name: &str) -> PathBuf {
    match platform {
        ppo_core::Platform::Mac => home.join("Library").join("Logs").join(app_name),
        _ => user_data.join("logs"),
    }
}

/// `process.resourcesPath` of a packaged launcher: `resources` beside the executable, or
/// `Contents/Resources` of the macOS bundle (the executable is in `Contents/MacOS`).
pub fn resources_path(platform: ppo_core::Platform, exe: &Path) -> PathBuf {
    let dir = exe.parent().unwrap_or(exe);
    match platform {
        ppo_core::Platform::Mac => dir.parent().unwrap_or(dir).join("Resources"),
        _ => dir.join("resources"),
    }
}

/// Node's `os.homedir()`: `HOME` (`USERPROFILE` on Windows), else the user database's answer.
pub fn node_home_dir() -> PathBuf {
    #[cfg(windows)]
    {
        match std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            Some(profile) => PathBuf::from(profile),
            None => windows::system_paths().home,
        }
    }
    #[cfg(unix)]
    {
        match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            Some(home) => PathBuf::from(home),
            None => passwd_home().unwrap_or_else(|| PathBuf::from("/")),
        }
    }
}

/// The home folder in the user database (`getpwuid_r`).
#[cfg(unix)]
pub(crate) fn passwd_home() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buffer = vec![0 as libc::c_char; 16384];
    // SAFETY: getpwuid_r writes into the structure and the buffer it is given, and leaves `result`
    // null when there is no entry; pw_dir points into the buffer, which is still alive here.
    unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        if libc::getpwuid_r(libc::getuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut result) != 0 || result.is_null() {
            return None;
        }
        if entry.pw_dir.is_null() {
            return None;
        }
        let bytes = std::ffi::CStr::from_ptr(entry.pw_dir).to_bytes().to_vec();
        (!bytes.is_empty()).then(|| PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_core::Platform;

    #[test]
    fn user_data_and_logs_follow_the_app_s_name() {
        let app_data = Path::new("appData");
        let user_data = default_user_data(app_data, "Brawl Online-dev");
        assert_eq!(user_data, app_data.join("Brawl Online-dev"));
        assert_eq!(default_logs(Platform::Windows, Path::new("home"), &user_data, "Brawl Online-dev"), user_data.join("logs"));
        assert_eq!(default_logs(Platform::Linux, Path::new("home"), &user_data, "Brawl Online-dev"), user_data.join("logs"));
        assert_eq!(
            default_logs(Platform::Mac, Path::new("home"), &user_data, "Brawl Online"),
            Path::new("home").join("Library").join("Logs").join("Brawl Online")
        );
    }

    #[test]
    fn resources_are_beside_the_executable_or_in_the_bundle() {
        let exe = Path::new("install").join("Brawl Online.exe");
        assert_eq!(resources_path(Platform::Windows, &exe), Path::new("install").join("resources"));
        assert_eq!(resources_path(Platform::Linux, &exe), Path::new("install").join("resources"));
        let mac = Path::new("Brawl Online.app").join("Contents").join("MacOS").join("Brawl Online");
        assert_eq!(resources_path(Platform::Mac, &mac), Path::new("Brawl Online.app").join("Contents").join("Resources"));
    }
}
