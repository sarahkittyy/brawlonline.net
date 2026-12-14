//! common/test_mode.ts.
// Development/test switches read from the environment. They only apply to unpackaged runs
// (`npm start`, or Electron on a production build in release/app) or when PPO_TEST_MODE=1,
// so an installed launcher ignores them unless a test asks for them explicitly.
//
//   PPO_USER_DATA_DIR          Electron userData folder (settings, sessions, logs, Dolphin User folders)
//   PPO_REMOTE_DEBUGGING_PORT  Chromium remote-debugging port (DevTools protocol)
//   PPO_HARNESS_PORT           appended to the netplay Dolphin as `--harness-port <port>`
//   PPO_DOLPHIN_EXTRA_ARGS     JSON array of extra netplay Dolphin arguments
//   PPO_PPLUS_RELEASE          JSON {version, url, size, sha256}: the P+ release zip to install instead
//                              of the pinned one (a small zip served from localhost)
//
// On macOS, test mode also runs with Chromium's use-mock-keychain (main.ts): no keychain prompts
// for a staging build's new ad hoc signature, and the real install's keychain item is left alone.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// Replaces the pinned P+ release (`PPLUS_RELEASE` in pplus_release.ts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestPPlusRelease {
    pub version: String,
    pub url: String,
    /// A whole number above 0, kept as the double JavaScript has (`1e3` is a size too).
    #[serde(serialize_with = "serialize_whole")]
    pub size: f64,
    pub sha256: String,
}

fn serialize_whole<S: serde::Serializer>(n: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    // JSON.stringify writes 1234, not 1234.0.
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        serializer.serialize_i64(*n as i64)
    } else {
        serializer.serialize_f64(*n)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestModeOptions {
    /// True when the switches below apply.
    pub active: bool,
    pub user_data_dir: Option<String>,
    pub remote_debugging_port: Option<u16>,
    pub harness_port: Option<u16>,
    pub dolphin_extra_args: Vec<String>,
    /// Replaces the pinned P+ release (`PPLUS_RELEASE` in pplus_release.ts).
    pub pplus_release: Option<TestPPlusRelease>,
}

/// `INACTIVE_TEST_MODE`.
pub fn inactive_test_mode() -> TestModeOptions {
    TestModeOptions {
        active: false,
        user_data_dir: None,
        remote_debugging_port: None,
        harness_port: None,
        dolphin_extra_args: Vec::new(),
        pplus_release: None,
    }
}

/// `class TestModeError extends Error {}` (its `name` stays "Error").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestModeError {
    pub message: String,
}

impl fmt::Display for TestModeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TestModeError {}

impl From<TestModeError> for ppo_ipc::IpcError {
    fn from(err: TestModeError) -> Self {
        ppo_ipc::IpcError::new(err.message)
    }
}

/// `process.env` as [`read_test_mode`] takes it: `read_test_mode(&process_env, packaged)`.
/// (A variable that is not Unicode reads as unset.)
pub fn process_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn value(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    let v = env(name)?;
    let trimmed = js::trim(&v);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn port(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Result<Option<u16>, TestModeError> {
    let Some(v) = value(env, name) else {
        return Ok(None);
    };
    // /^\d+$/ (ASCII digits), then 1..=65535. Leading zeros are fine ("00080" is 80).
    let digits = !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    let significant = v.trim_start_matches('0');
    let n = if digits && significant.len() <= 5 { significant.parse::<u32>().unwrap_or(0) } else { 0 };
    if !digits || !(1..=65535).contains(&n) {
        return Err(TestModeError {
            message: format!("{name} must be a port number (1-65535), got {}", js::json_string(&v)),
        });
    }
    Ok(Some(n as u16))
}

/// Reads the test switches. Throws TestModeError on malformed values (only when active).
///
/// `env` is `process.env` ([`process_env`], or a map's lookup in tests).
pub fn read_test_mode(env: &dyn Fn(&str) -> Option<String>, is_packaged: bool) -> Result<TestModeOptions, TestModeError> {
    let active = !is_packaged || value(env, "PPO_TEST_MODE").as_deref() == Some("1");
    if !active {
        return Ok(inactive_test_mode());
    }
    let mut dolphin_extra_args: Vec<String> = Vec::new();
    if let Some(extra) = value(env, "PPO_DOLPHIN_EXTRA_ARGS") {
        let parsed: Value = serde_json::from_str(&extra).unwrap_or(Value::Null);
        let strings: Option<Vec<String>> =
            parsed.as_array().and_then(|items| items.iter().map(|a| a.as_str().map(str::to_owned)).collect());
        match strings {
            Some(strings) => dolphin_extra_args = strings,
            None => {
                return Err(TestModeError {
                    message: format!("PPO_DOLPHIN_EXTRA_ARGS must be a JSON array of strings, got {extra}"),
                })
            }
        }
    }
    let mut pplus_release: Option<TestPPlusRelease> = None;
    if let Some(release) = value(env, "PPO_PPLUS_RELEASE") {
        let parsed: Value = serde_json::from_str(&release).unwrap_or(Value::Null);
        let read = || -> Option<TestPPlusRelease> {
            let version = parsed.get("version")?.as_str()?;
            let url = parsed.get("url")?.as_str()?;
            let size = parsed.get("size")?.as_f64()?;
            let sha256 = parsed.get("sha256")?.as_str()?;
            let hex = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if size.fract() != 0.0 || size <= 0.0 || !hex {
                return None;
            }
            Some(TestPPlusRelease { version: version.to_owned(), url: url.to_owned(), size, sha256: sha256.to_owned() })
        };
        match read() {
            Some(found) => pplus_release = Some(found),
            None => {
                return Err(TestModeError {
                    message: format!(
                        "PPO_PPLUS_RELEASE must be JSON {{\"version\", \"url\", \"size\", \"sha256\" (lowercase hex)}}, got {release}"
                    ),
                })
            }
        }
    }
    Ok(TestModeOptions {
        active,
        user_data_dir: value(env, "PPO_USER_DATA_DIR"),
        remote_debugging_port: port(env, "PPO_REMOTE_DEBUGGING_PORT")?,
        harness_port: port(env, "PPO_HARNESS_PORT")?,
        dolphin_extra_args,
        pplus_release,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;

    fn read(env: &[(&str, &str)], is_packaged: bool) -> Result<TestModeOptions, TestModeError> {
        let map: HashMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        read_test_mode(&|name| map.get(name).cloned(), is_packaged)
    }

    const ENV: [(&str, &str); 4] = [
        ("PPO_USER_DATA_DIR", " D:/scratch/a "),
        ("PPO_REMOTE_DEBUGGING_PORT", "9301"),
        ("PPO_HARNESS_PORT", "50001"),
        ("PPO_DOLPHIN_EXTRA_ARGS", r#"["-v", "D3D11"]"#),
    ];

    fn with(extra: (&'static str, &'static str)) -> Vec<(&'static str, &'static str)> {
        ENV.iter().copied().chain([extra]).collect()
    }

    #[test]
    fn is_active_unpackaged_or_packaged_with_ppo_test_mode_1() {
        assert_eq!(
            read(&ENV, false).unwrap(),
            TestModeOptions {
                active: true,
                user_data_dir: Some("D:/scratch/a".into()),
                remote_debugging_port: Some(9301),
                harness_port: Some(50001),
                dolphin_extra_args: vec!["-v".into(), "D3D11".into()],
                pplus_release: None,
            }
        );
        let packaged = read(&ENV, true).unwrap();
        assert!(!packaged.active);
        assert_eq!(packaged.user_data_dir, None);
        assert_eq!(packaged.remote_debugging_port, None);
        assert_eq!(packaged.harness_port, None);
        assert_eq!(packaged.dolphin_extra_args, Vec::<String>::new());
        assert!(read(&with(("PPO_TEST_MODE", "1")), true).unwrap().active);
        assert!(!read(&with(("PPO_TEST_MODE", "0")), true).unwrap().active);
    }

    #[test]
    fn defaults_to_nothing() {
        assert_eq!(
            read(&[], false).unwrap(),
            TestModeOptions {
                active: true,
                user_data_dir: None,
                remote_debugging_port: None,
                harness_port: None,
                dolphin_extra_args: vec![],
                pplus_release: None,
            }
        );
    }

    #[test]
    fn reads_a_replacement_p_release() {
        let sha = "ab".repeat(32);
        let release = json!({ "version": "test", "url": "http://127.0.0.1:8123/p.zip", "size": 1234, "sha256": sha });
        let text = release.to_string();
        let expected = TestPPlusRelease {
            version: "test".into(),
            url: "http://127.0.0.1:8123/p.zip".into(),
            size: 1234.0,
            sha256: sha.clone(),
        };
        assert_eq!(read(&[("PPO_PPLUS_RELEASE", &text)], false).unwrap().pplus_release, Some(expected.clone()));
        assert_eq!(serde_json::to_value(&expected).unwrap(), release);
        assert_eq!(read(&[("PPO_PPLUS_RELEASE", &text)], true).unwrap().pplus_release, None);
        assert!(read(&[("PPO_PPLUS_RELEASE", "{}")], false).unwrap_err().message.contains("PPO_PPLUS_RELEASE"));
        let negative = json!({ "version": "test", "url": "http://127.0.0.1:8123/p.zip", "size": -1, "sha256": sha });
        assert!(read(&[("PPO_PPLUS_RELEASE", &negative.to_string())], false).is_err());
    }

    #[test]
    fn rejects_malformed_values() {
        assert!(read(&[("PPO_HARNESS_PORT", "abc")], false).is_err());
        assert!(read(&[("PPO_REMOTE_DEBUGGING_PORT", "70000")], false).is_err());
        assert!(read(&[("PPO_DOLPHIN_EXTRA_ARGS", "-v D3D11")], false).unwrap_err().message.contains("JSON array"));
        assert!(read(&[("PPO_DOLPHIN_EXTRA_ARGS", "[1]")], false).unwrap_err().message.contains("JSON array"));
        // ignored (not parsed) when inactive
        assert!(!read(&[("PPO_HARNESS_PORT", "abc")], true).unwrap().active);
    }

    /// tests/golden/test_mode.json: readTestMode's answers and error texts.
    #[test]
    fn golden_test_mode() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/test_mode.json")).unwrap();
        let cases = golden["readTestMode"].as_array().unwrap();
        for case in cases {
            let env = case["env"].as_object().unwrap();
            let got = read_test_mode(
                &|name| env.get(name).map(|v| v.as_str().unwrap().to_owned()),
                case["isPackaged"].as_bool().unwrap(),
            );
            let got = match got {
                Ok(options) => json!({ "ok": options }),
                Err(err) => json!({ "error": err.message, "name": "Error" }),
            };
            assert_eq!(got.to_string(), case["out"].to_string(), "{}", case["env"]);
        }
        assert!(cases.len() >= 60, "{} cases", cases.len());
    }
}
