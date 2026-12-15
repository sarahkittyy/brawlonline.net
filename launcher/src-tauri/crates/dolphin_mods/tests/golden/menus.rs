//! menus.json: netplay_menu (since main's 269397231: activationAsOffline, and every card played alone too).

use std::sync::{Arc, Mutex};

use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::netplay_menu::*;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

fn hex(v: &Value) -> Vec<u8> {
    let s = v.as_str().unwrap();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn entries_json(e: &CodeMenuEntries) -> Value {
    json!({ "at": e.at.iter().map(|(o, t)| json!([o, t])).collect::<Vec<_>>(), "end": e.end })
}

fn table_json(e: Result<Option<AddonTable>, String>) -> (Option<Value>, Option<Value>) {
    match e {
        Ok(t) => (Some(json!(t.map(|t| json!({ "at": t.at, "lines": t.lines })))), None),
        Err(m) => (None, Some(json!(m))),
    }
}

#[test]
fn menus_walked() {
    let g = golden("menus.json");
    for case in g["menus"].as_array().unwrap() {
        let file = hex(&case["file"]);
        let e = code_menu_entries(&file);
        ppo_common::assert_json_eq!(entries_json(&e), case["entries"], "{}", case["file"]);
        let (table, error) = table_json(addon_table(&file, &e));
        ppo_common::assert_json_eq!(table.as_ref(), case.get("table"), "{}", case["file"]);
        ppo_common::assert_json_eq!(error.as_ref(), case.get("error"), "{}", case["file"]);
    }
}

#[test]
fn line_maps_and_indexes() {
    let g = golden("menus.json");
    for case in g["pairs"].as_array().unwrap() {
        let d = code_menu_entries(&hex(&case["data"]));
        let n = code_menu_entries(&hex(&case["dnet"]));
        let map = line_map(&d, &n);
        // (A Map of number keys: its insertion order is data.cmnu's walk order, which ascends.)
        ppo_common::assert_json_eq!(json!(map.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>()), case["map"]);
        for ix in case["indexes"].as_array().unwrap() {
            let out = remap_index(&hex(&ix["index"]), &d, &map);
            ppo_common::assert_json_eq!(json!(out.map(|o| to_hex(&o))), ix["out"], "{ix}");
        }
    }
}

fn node(v: &Value, lower: bool) -> Node {
    let name = v["name"].as_str().unwrap();
    let n = match v["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(|c| node(c, false)).collect()),
        None => Node::file(name, hex(&v["data"])),
    };
    if lower {
        n.lower_case()
    } else {
        n
    }
}

#[cfg(windows)]
#[test]
fn cards() {
    let g = golden("menus.json");
    let root = TempDir::new("golden-menus-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (i, card) in g["cards"].as_array().unwrap().iter().enumerate() {
        let lower = card["lowerCase"] == true;
        let tree: Vec<Node> = card["tree"].as_array().unwrap().iter().map(|t| node(t, lower)).collect();
        let image = root.join(&[&format!("card{i}.raw")]);
        std::fs::write(&image, build_fat(&BuildFat { fat: 32, partitioned: true, tree })).unwrap();
        let runs = card["runs"].as_array().unwrap().iter().map(|r| (r, false));
        let alone = card["aloneRuns"].as_array().unwrap().iter().map(|r| (r, true));
        for (run, alone) in runs.chain(alone) {
            let folder = run["folder"].as_str().unwrap();
            let logs = Arc::new(Mutex::new(Vec::<String>::new()));
            let l = logs.clone();
            let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
            let fix = netplay_menu_fix_sync_with(&image, folder, Some(&push), alone);
            let files: Vec<Value> = fix.iter().map(|f| json!({ "sdPath": f.sd_path, "data": to_hex(&f.data) })).collect();
            ppo_common::assert_json_eq!(json!(files), run["files"], "{folder} alone {alone}");
            let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
            ppo_common::assert_json_eq!(json!(logs), run["logs"], "{folder} alone {alone}");
        }
        std::fs::remove_file(&image).unwrap();
    }
    let junk = root.join(&["junk.raw"]);
    std::fs::write(&junk, vec![7u8; 4096]).unwrap();
    let images = [root.join(&["missing.raw"]), junk, root.str()];
    let errors = g["errors"].as_array().unwrap();
    for (k, image) in images.iter().enumerate() {
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = logs.clone();
        let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
        let fix = netplay_menu_fix_sync(image, "Cobalt", Some(&push));
        let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
        ppo_common::assert_json_eq!(json!({ "image": mask(image), "files": fix.len(), "logs": logs }), errors[2 * k]);
        ppo_common::assert_json_eq!(json!({ "image": mask(image), "quiet": netplay_menu_fix_sync(image, "Cobalt", None).len() }), errors[2 * k + 1]);
    }
    for (k, image) in images[..2].iter().enumerate() {
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = logs.clone();
        let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
        let fix = netplay_menu_fix_sync_with(image, "Cobalt", Some(&push), true);
        let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
        ppo_common::assert_json_eq!(json!({ "image": mask(image), "alone": true, "files": fix.len(), "logs": logs }), errors[6 + k]);
    }
    assert_eq!(errors.len(), 8);
}

#[test]
fn activations() {
    let g = golden("menus.json");
    let cases = g["activations"].as_array().unwrap();
    assert_eq!(cases.len(), 430);
    for case in cases {
        let (data, dnet) = (hex(&case["data"]), hex(&case["dnet"]));
        let got = match activation_as_offline(&dnet, &data) {
            Ok(out) => json!({ "data": case["data"], "dnet": case["dnet"], "out": out.map(|o| to_hex(&o)) }),
            Err(e) => json!({ "data": case["data"], "dnet": case["dnet"], "error": e.message }),
        };
        ppo_common::assert_json_eq!(got, *case);
    }
}
