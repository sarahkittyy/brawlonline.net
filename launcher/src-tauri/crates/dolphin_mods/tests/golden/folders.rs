//! folders.json: folder_import.

use ppo_common::node_path::{dirname, join};
use ppo_dolphin_mods::folder_import::*;
use serde_json::json;

use ppo_common::testing::platform_golden;
use crate::common::{golden, TempDir};

#[test]
fn names_and_picks() {
    let g = golden(&platform_golden("folders.json"));
    for case in g["names"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(clean_folder_name(case["folder"].as_str().unwrap())), case["name"], "{case}");
    }
    for case in g["picks"].as_array().unwrap() {
        let files: Vec<String> = case["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_owned()).collect();
        ppo_common::assert_json_eq!(json!(pick_launcher(&files)), case["launcher"], "{case}");
    }
}

#[cfg(windows)]
#[test]
fn folders() {
    let g = golden(&platform_golden("folders.json"));
    let root = TempDir::new("golden-folders-");
    let r = root.str();
    let mask = |t: Option<String>| t.map(|t| t.replace(&r, "<root>"));
    for (key, files) in g["trees"]["files"].as_object().unwrap() {
        for f in files.as_array().unwrap() {
            let f = f.as_str().unwrap();
            let p = join(&[&r, key, f]);
            if f.ends_with('/') {
                std::fs::create_dir_all(&p).unwrap();
            } else {
                std::fs::create_dir_all(dirname(&p)).unwrap();
                std::fs::write(&p, "x").unwrap();
            }
        }
    }
    for case in g["trees"]["results"].as_array().unwrap() {
        let folder = join(&[&r, case["key"].as_str().unwrap(), case["folder"].as_str().unwrap()]);
        let got = match find_mod_parts_sync(&folder) {
            Ok(p) => json!({"name": p.name, "launcherPath": mask(p.launcher_path), "sdPath": mask(p.sd_path)}),
            Err(e) => json!({ "error": e.message }),
        };
        let want = if case["error"].is_string() { json!({ "error": case["error"] }) } else { case["parts"].clone() };
        ppo_common::assert_json_eq!(got, want, "{case}");
    }
}
