//! Golden: Node's path module (tests/golden/node_path.golden.ts).

use crate::support::{golden, strings};
use ppo_dolphin_base::node_path::Flavor;
use serde_json::Value;

fn check(flavor: Flavor, g: &Value) {
    let cwd = g["cwd"].as_str().unwrap().to_string();
    let drive_cwd = |device: &str| g["driveCwd"].get(format!("={device}")).and_then(Value::as_str).map(str::to_string);
    let mut cases = 0;
    for case in g["join"].as_array().unwrap() {
        let parts = strings(&case["parts"]);
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        assert_eq!(flavor.join(&refs), case["out"].as_str().unwrap(), "join {parts:?}");
        cases += 1;
    }
    for case in g["resolve"].as_array().unwrap() {
        let parts = strings(&case["parts"]);
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        assert_eq!(flavor.resolve_from(&refs, &cwd, &drive_cwd), case["out"].as_str().unwrap(), "resolve {parts:?}");
        cases += 1;
    }
    for case in g["single"].as_array().unwrap() {
        let path = case["path"].as_str().unwrap();
        assert_eq!(flavor.normalize(path), case["normalize"].as_str().unwrap(), "normalize {path:?}");
        assert_eq!(flavor.dirname(path), case["dirname"].as_str().unwrap(), "dirname {path:?}");
        assert_eq!(flavor.basename(path), case["basename"].as_str().unwrap(), "basename {path:?}");
        assert_eq!(flavor.is_absolute(path), case["isAbsolute"].as_bool().unwrap(), "isAbsolute {path:?}");
        cases += 4;
    }
    for case in g["relative"].as_array().unwrap() {
        let (from, to) = (case["from"].as_str().unwrap(), case["to"].as_str().unwrap());
        assert_eq!(flavor.relative_from(from, to, &cwd, &drive_cwd), case["relative"].as_str().unwrap(), "relative {from:?} {to:?}");
        cases += 1;
    }
    assert!(cases > 1500, "{cases} cases");
}

#[test]
fn golden_win32() {
    check(Flavor::Win32, &golden("node_path")["win32"]);
}

#[test]
fn golden_posix() {
    check(Flavor::Posix, &golden("node_path")["posix"]);
}
