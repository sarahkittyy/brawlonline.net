//! Port of `main/bootstrap.ts`.

use crate::flags::ConfigFlags;
use ppo_common::launcher_update::{get_launcher_update_mode, LauncherUpdateMode};
use ppo_core::{AppInfo, Platform};
use serde::Serialize;
use std::sync::OnceLock;

/// The page's first answer from the main process (`getAppBootstrapSync`). The fields are in the
/// order the original's object literal writes them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrap {
    pub operating_system: String,
    pub flags: ConfigFlags,
    pub is_development: bool,
    pub is_mac: bool,
    pub is_linux: bool,
    pub is_windows: bool,
    /// process.arch: "x64" or "arm64" (Linux has a build of each).
    pub arch: String,
    pub locale: String,
    /// The updater's `UpdateState` (`{ status, version }`, main/app_updater.ts), when it has one. The
    /// original writes the key also when it has none.
    #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
    pub update_state: Option<serde_json::Value>,
    /// How a launcher update is offered: installed in place, or as a download (macOS, see MAC_SELF_UPDATE).
    pub launcher_update_mode: LauncherUpdateMode,
    /// The launcher's test mode (common/test_mode.ts): previews for screenshots and tests.
    pub test_mode: bool,
}

/// macos-release 3.4.0's names by Darwin major version (what os-name 5.1.0 asks).
const MACOS_NAMES: &[(u32, &str)] = &[
    (25, "Tahoe"),
    (24, "Sequoia"),
    (23, "Sonoma"),
    (22, "Ventura"),
    (21, "Monterey"),
    (20, "Big Sur"),
    (19, "Catalina"),
    (18, "Mojave"),
    (17, "High Sierra"),
    (16, "Sierra"),
    (15, "El Capitan"),
    (14, "Yosemite"),
    (13, "Mavericks"),
    (12, "Mountain Lion"),
    (11, "Lion"),
    (10, "Snow Leopard"),
    (9, "Leopard"),
    (8, "Tiger"),
    (7, "Panther"),
    (6, "Jaguar"),
    (5, "Puma"),
];

/// os-name 5.1.0's `osName(platform, release)` for macOS and Linux, with a release given.
fn os_name(platform: &str, release: &str) -> String {
    match platform {
        "darwin" => {
            // Number(release.split('.')[0])
            let major = crate::js::string_to_number(release.split('.').next().unwrap_or(""));
            let prefix = if major > 15.0 { "macOS" } else { "OS X" };
            match MACOS_NAMES.iter().find(|(n, _)| f64::from(*n) == major) {
                Some((_, name)) => format!("{prefix} {name}"),
                // macos-release answers "Unknown".
                None => prefix.to_string(),
            }
        }
        "linux" => {
            // release.replace(/^(\d+\.\d+).*/, '$1'): the rest of the first line goes.
            let bytes = release.as_bytes();
            let major = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
            let minor = if major > 0 && bytes.get(major) == Some(&b'.') {
                bytes[major + 1..].iter().take_while(|c| c.is_ascii_digit()).count()
            } else {
                0
            };
            let id = if minor > 0 {
                let matched = major + 1 + minor;
                let line_end = release[matched..]
                    .find(['\n', '\r', '\u{2028}', '\u{2029}'])
                    .map_or(release.len(), |at| matched + at);
                format!("{}{}", &release[..matched], &release[line_end..])
            } else {
                release.to_string()
            };
            if id.is_empty() {
                "Linux".to_string()
            } else {
                format!("Linux {id}")
            }
        }
        other => other.to_string(),
    }
}

/// The OS for the build info and bug reports, e.g. "Windows 11 (10.0.26100)" or "Linux 6.8 (6.8.0-45)".
/// Not os-name on Windows: for Windows 10 and 11 it runs `wmic os get Caption` to tell Windows Server
/// apart, or PowerShell where wmic is gone (Windows 11 24H2 on), synchronously, and the page's preload
/// waited for it (getAppBootstrapSync) at every start. Electron runs on Windows 10 and 11 only.
///
/// `platform` is `process.platform`, `release` is `os.release()`.
pub fn operating_system_name(platform: &str, release: &str) -> String {
    if platform == "win32" {
        // /^(\d+)\.(\d+)\.(\d+)/
        let mut parts = release.splitn(3, '.');
        let major = parts.next().unwrap_or("");
        let minor = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        let build = &rest[..rest.bytes().take_while(u8::is_ascii_digit).count()];
        let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        let matched = all_digits(major) && all_digits(minor) && !build.is_empty();
        let name = if matched && major == "10" && minor == "0" {
            if build.parse::<f64>().unwrap_or(0.0) >= 22000.0 {
                "Windows 11"
            } else {
                "Windows 10"
            }
        } else {
            "Windows"
        };
        return format!("{name} ({release})");
    }
    format!("{} ({release})", os_name(platform, release))
}

/// Node's `os.release()`: the kernel's release (`uname -r`; on Windows major.minor.build).
pub fn os_release() -> String {
    #[cfg(windows)]
    {
        // libuv (uv_os_uname) asks RtlGetVersion, which is not subject to the manifest's compatibility.
        #[repr(C)]
        struct OsVersionInfo {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            csd: [u16; 128],
        }
        #[link(name = "ntdll")]
        extern "system" {
            fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
        }
        let mut info = OsVersionInfo { size: std::mem::size_of::<OsVersionInfo>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
        // SAFETY: the structure is the one RtlGetVersion fills, with its size set.
        unsafe { RtlGetVersion(&mut info) };
        format!("{}.{}.{}", info.major, info.minor, info.build)
    }
    #[cfg(unix)]
    {
        // SAFETY: uname fills the structure it is given; the release is a C string in it.
        unsafe {
            let mut name: libc::utsname = std::mem::zeroed();
            if libc::uname(&mut name) != 0 {
                return String::new();
            }
            std::ffi::CStr::from_ptr(name.release.as_ptr()).to_string_lossy().into_owned()
        }
    }
}

static OPERATING_SYSTEM: OnceLock<String> = OnceLock::new();

/// What of the process the bootstrap reads besides the app itself.
pub struct BootstrapEnv<'a> {
    /// `process.env.NODE_ENV !== "production"`. The released launcher's build fixes NODE_ENV to
    /// "production": false there.
    pub is_development: bool,
    /// `readTestMode(process.env, app.isPackaged).active`
    pub test_mode: bool,
    pub flags: &'a ConfigFlags,
}

pub fn get_app_bootstrap(app: &AppInfo, env: BootstrapEnv, update_state: Option<serde_json::Value>) -> AppBootstrap {
    let operating_system =
        OPERATING_SYSTEM.get_or_init(|| operating_system_name(app.platform.node_name(), &os_release())).clone();

    AppBootstrap {
        operating_system,
        flags: *env.flags,
        is_development: env.is_development,
        is_mac: app.platform == Platform::Mac,
        is_linux: app.platform == Platform::Linux,
        is_windows: app.platform == Platform::Windows,
        arch: ppo_core::node_arch().to_string(),
        locale: app.locale.clone(),
        update_state,
        launcher_update_mode: get_launcher_update_mode(app.platform.node_name()),
        test_mode: env.test_mode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_10_and_11_by_the_build_number_without_asking_the_system() {
        assert_eq!(operating_system_name("win32", "10.0.19045"), "Windows 10 (10.0.19045)");
        assert_eq!(operating_system_name("win32", "10.0.22631"), "Windows 11 (10.0.22631)");
        assert_eq!(operating_system_name("win32", "10.0.26100"), "Windows 11 (10.0.26100)");
        assert_eq!(operating_system_name("win32", "6.3.9600"), "Windows (6.3.9600)");
    }

    #[test]
    fn names_macos_and_linux_as_before() {
        assert_eq!(operating_system_name("darwin", "23.4.0"), "macOS Sonoma (23.4.0)");
        assert_eq!(operating_system_name("linux", "6.8.0-45-generic"), "Linux 6.8 (6.8.0-45-generic)");
    }

    #[test]
    fn matches_os_name_on_many_releases() {
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/operating_system_name.json")).unwrap();
        let cases = golden.as_array().unwrap();
        assert!(cases.len() > 40);
        for case in cases {
            let (platform, release) = (case["platform"].as_str().unwrap(), case["release"].as_str().unwrap());
            assert_eq!(operating_system_name(platform, release), case["output"].as_str().unwrap(), "{platform} {release:?}");
        }
    }

    #[test]
    fn the_bootstrap_has_the_original_s_keys_in_its_order() {
        let app = AppInfo::for_tests("root");
        let flags = ConfigFlags { enable_i18n: true };
        let bootstrap = get_app_bootstrap(&app, BootstrapEnv { is_development: false, test_mode: true, flags: &flags }, None);
        let json = serde_json::to_value(&bootstrap).unwrap();
        let keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            [
                "operatingSystem",
                "flags",
                "isDevelopment",
                "isMac",
                "isLinux",
                "isWindows",
                "arch",
                "locale",
                "updateState",
                "launcherUpdateMode",
                "testMode"
            ]
        );
        assert!(ppo_ipc::js::is_undefined(&json["updateState"]));
        ppo_common::assert_json_eq!(json["flags"], serde_json::json!({ "enableI18n": true }));
        assert_eq!(json["locale"], "en-US");
        assert_eq!(json["testMode"], true);
        assert_eq!(json["operatingSystem"], operating_system_name(app.platform.node_name(), &os_release()));
        let with = get_app_bootstrap(
            &app,
            BootstrapEnv { is_development: false, test_mode: false, flags: &flags },
            Some(serde_json::json!({ "status": "succeeded", "version": "0.2.9" })),
        );
        assert_eq!(serde_json::to_value(&with).unwrap()["updateState"]["version"], "0.2.9");
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_release_of_this_windows() {
        let release = os_release();
        let parts: Vec<&str> = release.split('.').collect();
        assert_eq!(parts.len(), 3, "{release}");
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()), "{release}");
        assert_eq!(parts[0], "10");
    }
}
