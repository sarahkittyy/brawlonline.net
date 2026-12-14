//! stages.json: netplay_stages.

use std::sync::{Arc, Mutex};

use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::netplay_stages::*;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

fn hex(v: &Value) -> Vec<u8> {
    let s = v.as_str().unwrap();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn ids(v: &Value) -> Vec<u32> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
}

fn pages(v: &Value) -> Vec<Vec<u32>> {
    v.as_array().unwrap().iter().map(ids).collect()
}

#[test]
fn switch_files() {
    let g = golden("stages.json");
    for case in g["files"].as_array().unwrap() {
        let rss = hex(&case["rss"]);
        ppo_common::assert_json_eq!(json!(switch_file_pages(&rss)), case["pages"], "{}", case["rss"]);
        let without = without_stages(&rss, &ids(&case["hide"]));
        ppo_common::assert_json_eq!(json!(without.map(|w| to_hex(&w))), case["without"], "{}", case["rss"]);
        let random = random_switch(&rss, &pages(&case["switchPages"]), &ids(&case["stages"]));
        ppo_common::assert_json_eq!(json!(random.map(|w| to_hex(&w))), case["random"], "{}", case["rss"]);
    }
}

fn node(v: &Value) -> Node {
    let name = v["name"].as_str().unwrap();
    match v["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(node).collect()),
        None => Node::file(name, hex(&v["data"])),
    }
}

#[cfg(windows)]
#[test]
fn cards() {
    let g = golden("stages.json");
    let root = TempDir::new("golden-stages-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (i, card) in g["cards"].as_array().unwrap().iter().enumerate() {
        let tree: Vec<Node> = card["tree"].as_array().unwrap().iter().map(node).collect();
        let image = root.join(&[&format!("card{i}.raw")]);
        std::fs::write(&image, build_fat(&BuildFat { fat: 32, partitioned: true, tree })).unwrap();
        for run in card["runs"].as_array().unwrap() {
            let (folder, game) = (run["folder"].as_str().unwrap(), run["game"].as_str().unwrap());
            let logs = Arc::new(Mutex::new(Vec::<String>::new()));
            let l = logs.clone();
            let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
            let fix = netplay_stage_switch_fix_sync(&image, folder, game, Some(&push));
            let files: Vec<Value> = fix.iter().map(|f| json!({ "sdPath": f.sd_path, "data": to_hex(&f.data) })).collect();
            ppo_common::assert_json_eq!(json!(files), run["files"], "card {i} {folder} {game}");
            let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
            ppo_common::assert_json_eq!(json!(logs), run["logs"], "card {i} {folder} {game}");
        }
        std::fs::remove_file(&image).unwrap();
    }
    let junk = root.join(&["junk.raw"]);
    std::fs::write(&junk, vec![7u8; 4096]).unwrap();
    let mut errors = g["errors"].as_array().unwrap().iter();
    for image in [root.join(&["missing.raw"]), junk] {
        for game in ["cobalt-1.35", "pplus"] {
            let logs = Arc::new(Mutex::new(Vec::<String>::new()));
            let l = logs.clone();
            let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
            let fix = netplay_stage_switch_fix_sync(&image, "Mod", game, Some(&push));
            let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
            ppo_common::assert_json_eq!(&json!({ "image": mask(&image), "game": game, "files": fix.len(), "logs": logs }), errors.next().unwrap());
        }
    }
}
