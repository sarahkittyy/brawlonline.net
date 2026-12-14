//! What the crates took from Node's `process` and Electron's `app` as plain values: `process.env`,
//! `process.platform`, `process.arch`, `app.runningUnderARM64Translation`,
//! `app.commandLine.getSwitchValue`, and the folder `createDatabase` names for its migrations.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `process.env[name]`, the shape every crate's setup takes.
pub type Env = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// `process.env[name]` of this process. Windows' names are matched without regard to case, as
/// Node's `process.env` matches them there (the system's own lookup does). A value that is not
/// valid Unicode is read as Node reads it, with U+FFFD for what does not decode.
pub fn process_env() -> Env {
    Arc::new(|name: &str| {
        if name.is_empty() || name.contains(['=', '\0']) {
            return None;
        }
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })
}

/// `process.platform`.
pub fn platform() -> &'static str {
    ppo_core::Platform::current().node_name()
}

/// `process.arch`.
pub fn arch() -> &'static str {
    ppo_core::node_arch()
}

/// `app.runningUnderARM64Translation`: an x64 launcher on an Arm64 PC (Windows' x64 emulation,
/// macOS' Rosetta 2). False for a launcher built for Arm64, and on Linux.
pub fn running_under_arm64_translation() -> bool {
    if cfg!(target_arch = "aarch64") {
        return false;
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::{IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64};
        use windows::Win32::System::Threading::{GetCurrentProcess, IsWow64Process2};
        let (mut process, mut native) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
        // SAFETY: the current process' pseudo handle and two out values.
        let asked = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) };
        asked.is_ok() && native == IMAGE_FILE_MACHINE_ARM64
    }
    #[cfg(target_os = "macos")]
    {
        // Electron (and Chromium's base::mac::GetCPUType) ask `sysctl.proc_translated`. Not run.
        extern "C" {
            fn sysctlbyname(name: *const std::ffi::c_char, old: *mut std::ffi::c_void, old_len: *mut usize, new: *mut std::ffi::c_void, new_len: usize) -> i32;
        }
        let mut translated: i32 = 0;
        let mut len = std::mem::size_of::<i32>();
        // SAFETY: a NUL-ended name and an i32 to fill.
        let status = unsafe { sysctlbyname(c"sysctl.proc_translated".as_ptr(), (&mut translated as *mut i32).cast(), &mut len, std::ptr::null_mut(), 0) };
        status == 0 && translated == 1
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        false
    }
}

/// `app.commandLine.getSwitchValue(name)`: the value of `--name=value` on the launcher's command
/// line ("" when the switch is absent or has no value). Chromium reads switches up to a lone `--`;
/// a later one of the same name wins. (On Windows Chromium also takes `-name` and `/name`; the
/// launcher is never started so, and they are read here as Chromium reads them.)
pub fn switch_value(argv: &[String], name: &str) -> String {
    let mut value = String::new();
    for arg in argv.iter().skip(1) {
        if arg == "--" {
            break;
        }
        let body = if let Some(rest) = arg.strip_prefix("--") {
            rest
        } else if cfg!(windows) {
            match arg.strip_prefix('-').or_else(|| arg.strip_prefix('/')) {
                Some(rest) => rest,
                None => continue,
            }
        } else {
            continue;
        };
        let (key, val) = body.split_once('=').unwrap_or((body, ""));
        // Chromium lower-cases switch names on Windows.
        let same = if cfg!(windows) { key.eq_ignore_ascii_case(name) } else { key == name };
        if same {
            value = val.to_string();
        }
    }
    value
}

/// database/create_database.ts: `app.isPackaged || process.env.NODE_ENV === "production" ?
/// path.join(app.getAppPath(), "dist", "migrations") : path.join(__dirname, "./migrations")`. The
/// app path is the packaged launcher's `resources/app.asar`, or the checkout's `release/app` (what
/// `electron release/app` runs); a development run's `__dirname` is `src/database` (ts-node). Only
/// the log line "Running migrations in ..." shows it: the port's migrations are in the database
/// crate.
pub fn migrations_folder(packaged: bool, node_env_production: bool, resources: &Path, launcher_dir: &Path) -> PathBuf {
    if packaged {
        resources.join("app.asar").join("dist").join("migrations")
    } else if node_env_production {
        launcher_dir.join("release").join("app").join("dist").join("migrations")
    } else {
        launcher_dir.join("src").join("database").join("migrations")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_switch_value_is_the_last_one_given_before_a_lone_double_dash() {
        let line = argv(&["brawl-online.exe", "--ozone-platform-hint=auto", "file.slp", "--ozone-platform-hint=wayland", "--", "--ozone-platform-hint=x11"]);
        assert_eq!(switch_value(&line, "ozone-platform-hint"), "wayland");
        assert_eq!(switch_value(&line, "missing"), "");
        assert_eq!(switch_value(&argv(&["exe", "--flag"]), "flag"), "");
        // The program's own name is no switch.
        assert_eq!(switch_value(&argv(&["--flag=a"]), "flag"), "");
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_switch_name_is_matched_without_case_and_may_start_with_one_dash_or_a_slash() {
        assert_eq!(switch_value(&argv(&["exe", "--Name=1"]), "name"), "1");
        assert_eq!(switch_value(&argv(&["exe", "-name=2"]), "name"), "2");
        assert_eq!(switch_value(&argv(&["exe", "/name=3"]), "name"), "3");
    }

    #[test]
    fn the_migrations_folder_is_create_database_ts_one() {
        let (resources, launcher) = (Path::new("R"), Path::new("L"));
        assert_eq!(migrations_folder(true, false, resources, launcher), Path::new("R").join("app.asar").join("dist").join("migrations"));
        assert_eq!(migrations_folder(false, true, resources, launcher), Path::new("L").join("release").join("app").join("dist").join("migrations"));
        assert_eq!(migrations_folder(false, false, resources, launcher), Path::new("L").join("src").join("database").join("migrations"));
    }

    #[test]
    fn process_env_reads_this_process_environment_and_refuses_names_no_system_has() {
        let env = process_env();
        assert!(env("PATH").is_some());
        assert_eq!(env(""), None);
        assert_eq!(env("A=B"), None);
        #[cfg(windows)]
        assert_eq!(env("path"), env("PATH"));
    }

    #[test]
    fn node_names_of_platform_and_arch() {
        assert!(["win32", "darwin", "linux"].contains(&platform()));
        assert!(["x64", "arm64"].contains(&arch()));
        if cfg!(target_arch = "aarch64") {
            assert!(!running_under_arm64_translation());
        }
    }
}
