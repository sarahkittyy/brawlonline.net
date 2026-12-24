//! sd_listing.json: sd_listing (the tool runs through fake_dolphin_tool.js: `node` with NODE_OPTIONS).

use std::sync::{Arc, Mutex};

use ppo_common::node_error::NodeError;
use ppo_dolphin_mods::sd_listing::*;
use ppo_dolphin_mods::types::ModSdCardCheck;
use serde_json::{json, Value};

use crate::common::{golden, rt};

/// The check as serialized (whole numbers without ".0"), except that a number JSON cannot hold
/// is the text the golden file's emit writes for it (JSON.stringify would write null there too).
fn wire(check: &ModSdCardCheck) -> Value {
    let mut v = serde_json::to_value(check).unwrap();
    if let ModSdCardCheck::Differs { bytes, files, .. } = check {
        for (key, n) in [("bytes", *bytes), ("files", *files)] {
            if !n.is_finite() {
                v[key] = json!(if n.is_nan() { "NaN" } else if n > 0.0 { "Infinity" } else { "-Infinity" });
            }
        }
    }
    v
}

#[test]
fn answers_read() {
    let g = golden("sd_listing.json");
    for case in g["answers"].as_array().unwrap() {
        let out = parse_sd_compare(case["text"].as_str().unwrap());
        ppo_common::assert_json_eq!(out.as_ref().map(wire).unwrap_or(Value::Null), case["out"], "{}", case["text"]);
    }
}

#[test]
fn the_question() {
    let g = golden("sd_listing.json");
    let differs = ModSdCardCheck::Differs { bytes: 2097152.0, files: 31.0, names: vec!["rex_/a.pac".into()], files_known: true };
    for case in g["checks"].as_array().unwrap() {
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let (l, c1, c2) = (logs.clone(), calls.clone(), calls.clone());
        let log = move |m: &str| l.lock().unwrap().push(m.to_owned());
        let fetch = case["fetch"].as_str().unwrap().to_owned();
        let compare = case["compare"].as_str().unwrap().to_owned();
        let d = differs.clone();
        let result = rt().block_on(check_room_card(
            case["own"].as_str(),
            case["room"].as_str().unwrap(),
            move || async move {
                c1.lock().unwrap().push("fetch".into());
                match fetch.as_str() {
                    "throws" => Err(NodeError::plain("network")),
                    "empty-throw" => Err(NodeError::plain("")),
                    "null" => Ok(None),
                    _ => Ok(Some(vec![9, 9])),
                }
            },
            move |listing: Vec<u8>| async move {
                c2.lock().unwrap().push(format!("compare {}", listing.iter().map(u8::to_string).collect::<Vec<_>>().join(",")));
                match compare.as_str() {
                    "throws" => Err(NodeError::plain("Error: the listing is of another card")),
                    "zero" => Ok(ModSdCardCheck::Differs { bytes: 0.0, files: 0.0, names: vec![], files_known: true }),
                    _ => Ok(d),
                }
            },
            Some(&log),
        ));
        ppo_common::assert_json_eq!(wire(&result), case["result"], "{case}");
        ppo_common::assert_json_eq!(json!(*calls.lock().unwrap()), case["calls"], "{case}");
        ppo_common::assert_json_eq!(json!(*logs.lock().unwrap()), case["logs"], "{case}");
    }
}

fn code_of(e: &NodeError) -> Value {
    if e.code.is_empty() { Value::Null } else { json!(e.code) }
}

/// `<tmp>\brawl-online-sd-[room-]listing-<uuid>.bin` for the scratch file's name.
fn mask(t: &str, tmp: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(at) = rest.find("brawl-online-sd-") {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let prefix = if tail.starts_with("brawl-online-sd-room-listing-") { "brawl-online-sd-room-listing-" } else { "brawl-online-sd-listing-" };
        if tail.starts_with(prefix) && tail.len() >= prefix.len() + 40 && &tail[prefix.len() + 36..prefix.len() + 40] == ".bin" {
            out.push_str(prefix);
            out.push_str("<uuid>.bin");
            rest = &tail[prefix.len() + 40..];
        } else {
            out.push_str("brawl-online-sd-");
            rest = &tail["brawl-online-sd-".len()..];
        }
    }
    out.push_str(rest);
    out.replace(tmp, "<tmp>")
}

#[cfg(windows)]
#[test]
fn the_tool() {
    let g = golden("sd_listing.json");
    let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join("fake_dolphin_tool.js");
    // (Only this test starts node in this test binary.)
    std::env::set_var("NODE_OPTIONS", format!("--require \"{}\"", fake.to_string_lossy().replace('\\', "/")));
    // A temp folder of its own: the files left in it are counted, and a launcher running on this PC makes and
    // removes files of the same names in the shared one.
    let old_temp = std::env::var_os("TEMP");
    let own = std::env::temp_dir().join(format!("ppo-sd-listing-test-{}", std::process::id()));
    std::fs::create_dir_all(&own).unwrap();
    std::env::set_var("TEMP", &own);
    let tmp = ppo_common::node_os::tmpdir();
    let scratch = || std::fs::read_dir(&tmp).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("brawl-online-sd-")).count();
    let before = scratch();
    let user = "C:\\User Folder\\\u{e9}";
    let mut tools = g["tools"].as_array().unwrap().iter();
    for mode in ["root", "nolisting", "badroot", "shortroot", "fail-err", "fail-out", "fail-none"] {
        let got = match rt().block_on(read_sd_listing("node", mode, user)) {
            Ok(r) => json!({ "call": "read", "mode": mode, "root": r.root, "listing": mask(&r.listing.iter().map(|&b| b as char).collect::<String>(), &tmp) }),
            Err(e) => json!({ "call": "read", "mode": mode, "error": mask(&e.message, &tmp), "code": code_of(&e) }),
        };
        ppo_common::assert_json_eq!(&got, tools.next().unwrap());
    }
    for mode in ["answer", "many", "zero", "junk", "refuse"] {
        for listing in [vec![1u8, 2, 3], vec![0], vec![]] {
            let got = match rt().block_on(compare_sd_listing("node", mode, user, &listing, &"b".repeat(64))) {
                Ok(r) => json!({ "call": "compare", "mode": mode, "listing": listing, "result": wire(&r) }),
                Err(e) => json!({ "call": "compare", "mode": mode, "listing": listing, "error": mask(&e.message, &tmp) }),
            };
            ppo_common::assert_json_eq!(&got, tools.next().unwrap());
        }
    }
    let missing = ppo_common::node_path::join(&[&tmp, "no-such-tool", "DolphinTool.exe"]);
    let e = rt().block_on(read_sd_listing(&missing, "root", "u")).unwrap_err();
    ppo_common::assert_json_eq!(&json!({ "call": "read", "mode": "missing", "error": mask(&e.message, &tmp), "code": code_of(&e) }), tools.next().unwrap());
    let e = rt().block_on(compare_sd_listing(&missing, "answer", "u", &[1], &"a".repeat(64))).unwrap_err();
    ppo_common::assert_json_eq!(&json!({ "call": "compare", "mode": "missing", "error": mask(&e.message, &tmp), "code": code_of(&e) }), tools.next().unwrap());
    std::env::remove_var("NODE_OPTIONS");
    let left = scratch() - before;
    match old_temp {
        Some(t) => std::env::set_var("TEMP", t),
        None => std::env::remove_var("TEMP"),
    }
    let _ = std::fs::remove_dir_all(&own);
    ppo_common::assert_json_eq!(json!(left), g["scratchLeft"]);
}
