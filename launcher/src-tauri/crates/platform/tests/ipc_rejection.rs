//! The "(ipc)" line utils/ipc.ts writes when an endpoint's handler rejects (`log.error(err)`), as
//! electron-log 5.4.3 wrote it under the launcher's Electron for rejections of many kinds
//! (tests/golden/ipc_rejection.json, made by tests/golden/ipc_rejection.golden.js through the real
//! utils/ipc.ts and ipcMain), against `ipc_rejection_line` of the IpcError a crate of the port
//! makes for the same rejection.

use ppo_ipc::IpcError;
use ppo_platform::log::ipc_rejection_line;
use serde_json::Value;

/// The IpcError the port's crates make for a handler that rejects with this value: an Error by its
/// name and message, an object or an array with the value kept (`IpcError::thrown_value`), anything
/// else by its `String()` with no name.
fn port_error(given: &Value) -> IpcError {
    if let Some(error) = given.get("error") {
        return IpcError::named(error["name"].as_str().unwrap(), error["message"].as_str().unwrap());
    }
    if given.get("undefined").is_some() {
        return IpcError::named("", "undefined");
    }
    let thrown = &given["thrown"];
    match thrown {
        Value::Object(_) => IpcError::thrown_value("[object Object]", thrown.clone()),
        Value::Array(_) => IpcError::thrown_value("(its String(), which the page gets)", thrown.clone()),
        Value::String(text) => IpcError::named("", text.clone()),
        // (a number, a boolean, null: JSON writes these as String() does)
        other => IpcError::named("", other.to_string()),
    }
}

#[test]
fn an_endpoints_rejection_is_logged_as_utils_ipc_ts_logs_it() {
    let golden: Value = serde_json::from_str(include_str!("golden/ipc_rejection.json")).expect("ipc_rejection.json");
    let cases = golden["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 20);
    let prefix = "[2026-12-15 10:04:05.078] [error] (ipc) ";
    let mut differ = Vec::new();
    for case in cases {
        assert_eq!(case["rejected"], Value::Bool(true));
        let file = case["file"].as_str().unwrap();
        let expected = file.strip_prefix(prefix).unwrap_or_else(|| panic!("{file}"));
        let expected = expected.strip_suffix("\r\n").or_else(|| expected.strip_suffix('\n')).unwrap_or(expected);
        let mine = ipc_rejection_line(&port_error(&case["given"]));
        if mine != expected {
            differ.push(format!("{}: {mine:?} where electron-log wrote {expected:?}", case["name"]));
        }
        // An Error's stack frames (a Rust error has none: PORTING.md's deviations) are all that is left out.
        assert_eq!(case["frames"].as_u64().unwrap() > 0, case["given"].get("error").is_some(), "{}", case["name"]);
    }
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}
