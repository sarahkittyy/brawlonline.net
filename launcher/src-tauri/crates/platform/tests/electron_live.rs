//! The Rust answers beside the launcher's own Electron's, on this PC: the folders of `app.getPath`,
//! the locale, the system's release, and the registry values of `app.setAsDefaultProtocolClient`.
//!
//! Electron runs tests/golden/electron_app.probe.js with its profile in the build's scratch folder.
//! The registry part uses two scheme names made for the test, whose keys it deletes. Skipped where
//! the launcher's Electron is not installed (launcher/node_modules).
#![cfg(windows)]

use ppo_core::Platform;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn electron() -> Option<PathBuf> {
    let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../node_modules/electron/dist/electron.exe");
    exe.is_file().then_some(exe)
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-platform").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

/// Runs the probe and reads what it wrote. The process is stopped if it is not done in a minute.
fn probe(electron: &Path, scratch: &Path, schemes: &[&str]) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/electron_app.probe.js");
    let out = scratch.join(format!("probe-{}.json", schemes.len()));
    let mut child = Command::new(electron)
        .arg(&script)
        .arg(scratch)
        .arg(&out)
        .args(schemes)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Electron starts");
    let started = Instant::now();
    loop {
        match child.try_wait().expect("the probe's state") {
            Some(status) => {
                assert!(status.success(), "the probe ended with {status}");
                break;
            }
            None if started.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the probe did not end in a minute");
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    serde_json::from_str(&std::fs::read_to_string(&out).expect("the probe's answers")).expect("JSON")
}

fn path_of(value: &Value) -> PathBuf {
    PathBuf::from(value.as_str().unwrap_or_else(|| panic!("a path, not {value}")))
}

#[test]
fn the_folders_locale_and_release_are_electrons() {
    let Some(electron) = electron() else {
        eprintln!("skipped: the launcher's Electron is not installed");
        return;
    };
    let dir = scratch("electron-app");
    let seen = probe(&electron, &dir, &[]);
    assert_eq!(seen["platform"], "win32");

    // app.getPath
    let paths = ppo_platform::paths::system_paths();
    assert_eq!(paths.home, path_of(&seen["paths"]["home"]));
    assert_eq!(paths.app_data, path_of(&seen["paths"]["appData"]));
    assert_eq!(paths.temp, path_of(&seen["paths"]["temp"]));
    assert_eq!(paths.desktop, path_of(&seen["paths"]["desktop"]));
    assert_eq!(paths.documents, path_of(&seen["paths"]["documents"]));
    assert_eq!(paths.downloads, path_of(&seen["paths"]["downloads"]));
    assert_eq!(paths.videos, path_of(&seen["paths"]["videos"]));
    // "exe" is the running program: Electron's there, this test's here.
    assert_eq!(path_of(&seen["paths"]["exe"]), path_of(&seen["execPath"]));
    assert_eq!(paths.exe, std::env::current_exe().unwrap());
    assert_eq!(ppo_platform::paths::node_home_dir(), paths.home);

    // userData is <appData>/<name>, logs is <userData>/logs, and asking for either makes the folder.
    let name = seen["name"].as_str().unwrap();
    assert_eq!(name, "PPO Probe-dev");
    let user_data = ppo_platform::paths::default_user_data(&dir.join("appData"), name);
    assert_eq!(user_data, path_of(&seen["userData"]));
    assert_eq!(ppo_platform::paths::default_logs(Platform::Windows, &paths.home, &user_data, name), path_of(&seen["logs"]));
    assert_eq!(seen["userDataExistsBeforeGet"], false);
    assert_eq!(seen["userDataExistsAfterGet"], true);
    assert_eq!(seen["logsExistsBeforeGet"], false);
    assert_eq!(seen["logsExistsAfterGet"], true);

    // process.resourcesPath
    assert_eq!(ppo_platform::paths::resources_path(Platform::Windows, &path_of(&seen["execPath"])), path_of(&seen["resourcesPath"]));

    // app.getLocale(), which is empty until the app is ready, and os.release()
    assert_eq!(seen["localeBeforeReady"], "");
    assert_eq!(ppo_platform::locale::app_locale(), seen["locale"].as_str().unwrap());
    assert_eq!(ppo_platform::bootstrap::os_release(), seen["osRelease"].as_str().unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

/// `reg query <key> /s`, with the scheme's name taken out so two schemes' keys can be compared.
fn registry_tree(scheme: &str) -> String {
    let key = format!("HKCU\\Software\\Classes\\{scheme}");
    let output = Command::new("reg").args(["query", &key, "/s"]).output().expect("reg query");
    assert!(output.status.success(), "{key} is not there");
    String::from_utf8_lossy(&output.stdout).replace(scheme, "<scheme>")
}

/// Deletes the test's own keys when the test ends, however it ends.
struct Schemes([String; 2]);

impl Drop for Schemes {
    fn drop(&mut self) {
        for scheme in &self.0 {
            assert!(scheme.starts_with("ppo-platform-test-"));
            let key = format!("HKCU\\Software\\Classes\\{scheme}");
            let _ = Command::new("reg").args(["delete", &key, "/f"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }
}

#[test]
fn the_registry_values_are_electrons() {
    use ppo_platform::url_scheme::windows::{is_default_protocol_client, set_as_default_protocol_client};
    let Some(electron) = electron() else {
        eprintln!("skipped: the launcher's Electron is not installed");
        return;
    };
    let dir = scratch("electron-scheme");
    let pid = std::process::id();
    let schemes = Schemes([format!("ppo-platform-test-a-{pid}"), format!("ppo-platform-test-b-{pid}")]);
    let [by_electron, by_rust] = &schemes.0;

    // Electron registers the first scheme for itself.
    let seen = probe(&electron, &dir, &[by_electron]);
    let exe = path_of(&seen["execPath"]);
    assert_eq!(seen["isDefaultBeforeSet"], false);
    assert_eq!(seen["setResult"], true);
    assert_eq!(seen["isDefaultAfterSet"], true);

    // Rust reads Electron's key as Electron does,
    assert!(is_default_protocol_client(by_electron, &exe));
    assert!(!is_default_protocol_client(by_electron, &exe.with_file_name("other.exe")));
    assert!(!is_default_protocol_client(by_rust, &exe));
    // writes the same values under the second scheme,
    assert!(set_as_default_protocol_client(by_rust, &exe));
    assert!(is_default_protocol_client(by_rust, &exe));
    let electrons = registry_tree(by_electron);
    assert!(electrons.contains("URL Protocol") && electrons.contains("URL:<scheme>") && electrons.contains("shell\\open\\command"), "{electrons}");
    assert_eq!(registry_tree(by_rust), electrons);
    // and Electron takes Rust's key for its own.
    let seen = probe(&electron, &dir, &["-", by_rust]);
    assert_eq!(seen["isDefaultOfChecked"], true);

    drop(schemes);
    for scheme in [format!("ppo-platform-test-a-{pid}"), format!("ppo-platform-test-b-{pid}")] {
        let key = format!("HKCU\\Software\\Classes\\{scheme}");
        let left = Command::new("reg").args(["query", &key]).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
        assert!(!left.success(), "{key} is still there");
    }
    let _ = std::fs::remove_dir_all(dir);
}
