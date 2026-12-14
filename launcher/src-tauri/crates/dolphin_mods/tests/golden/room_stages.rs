//! room_stages.json: room_stage and stage_substages.

use std::sync::{Arc, Mutex};

use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::netplay_menu::CardFile;
use ppo_dolphin_mods::room_stage::*;
use ppo_dolphin_mods::stage_substages::*;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

fn hex(v: &Value) -> Vec<u8> {
    let s = v.as_str().unwrap();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

#[test]
fn files_read() {
    let g = golden("room_stages.json");
    for case in g["asls"].as_array().unwrap() {
        ppo_common::assert_json_eq!(json!(asl_names(&hex(&case["file"]))), case["names"], "{}", case["file"]);
    }
    for case in g["stexes"].as_array().unwrap() {
        let b = hex(&case["file"]);
        ppo_common::assert_json_eq!(json!(stex_stage_file(&b)), case["stage"], "{}", case["file"]);
        assert_eq!(serde_json::to_string(&stex_substages(&b)).unwrap(), serde_json::to_string(&case["substages"]).unwrap(), "{}", case["file"]);
    }
}

fn node(v: &Value) -> Node {
    let name = v["name"].as_str().unwrap();
    match v["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(node).collect()),
        None => Node::file(name, hex(&v["data"])),
    }
}

type Fix = fn(&str, &str, Option<&dyn Fn(&str)>) -> Vec<CardFile>;

fn run(fix: Fix, image: &str, folder: &str, mask: &dyn Fn(&str) -> String) -> (Vec<CardFile>, Vec<String>) {
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = logs.clone();
    let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
    let files = fix(image, folder, Some(&push));
    let logs = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
    (files, logs)
}

fn cards(name: &str, fix: Fix, g: &Value, root: &TempDir) {
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (i, card) in g[name].as_array().unwrap().iter().enumerate() {
        let tree: Vec<Node> = card["tree"].as_array().unwrap().iter().map(node).collect();
        let image = root.join(&[&format!("card{i}.raw")]);
        std::fs::write(&image, build_fat(&BuildFat { fat: 32, partitioned: true, tree })).unwrap();
        for r in card["runs"].as_array().unwrap() {
            let folder = r["folder"].as_str().unwrap();
            let (files, logs) = run(fix, &image, folder, &mask);
            let files: Vec<Value> = files.iter().map(|f| json!({ "sdPath": f.sd_path, "data": to_hex(&f.data) })).collect();
            ppo_common::assert_json_eq!(json!(files), r["files"], "{name} {i} {folder}");
            ppo_common::assert_json_eq!(json!(logs), r["logs"], "{name} {i} {folder}");
        }
        std::fs::remove_file(&image).unwrap();
    }
}

#[cfg(windows)]
#[test]
fn room_and_substage_fixes() {
    let g = golden("room_stages.json");
    let root = TempDir::new("golden-room-stages-");
    cards("rooms", room_stage_fix_sync, &g, &root);
    cards("subs", substage_fix_sync, &g, &root);
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    let junk = root.join(&["junk.raw"]);
    std::fs::write(&junk, vec![7u8; 4096]).unwrap();
    let mut errors = g["errors"].as_array().unwrap().iter();
    for image in [root.join(&["missing.raw"]), junk] {
        for (name, fix) in [("room", room_stage_fix_sync as Fix), ("substages", substage_fix_sync as Fix)] {
            let (files, logs) = run(fix, &image, "rex_", &mask);
            ppo_common::assert_json_eq!(&json!({ "image": mask(&image), "name": name, "files": files.len(), "logs": logs }), errors.next().unwrap());
        }
    }
}
