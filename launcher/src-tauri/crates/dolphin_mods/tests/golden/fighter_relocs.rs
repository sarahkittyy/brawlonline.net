//! fighter_relocs.json: fighter_relocs (main's 7518f791f).

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use ppo_brawl_assets::testing::fat_image::{build_fat, BuildFat, Node};
use ppo_dolphin_mods::fighter_relocs::*;
use serde_json::{json, Value};

use crate::common::{golden, TempDir};

fn hex(v: &Value) -> Vec<u8> {
    let s = v.as_str().unwrap();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

/// The script's `out === pac ? "same" : hex`.
fn same_or_hex(out: Cow<'_, [u8]>) -> Value {
    match out {
        Cow::Borrowed(_) => json!("same"),
        Cow::Owned(b) => json!(to_hex(&b)),
    }
}

#[test]
fn movesets() {
    let g = golden("fighter_relocs.json");
    let cases = g["movesets"].as_array().unwrap();
    assert_eq!(cases.len(), 506);
    for (k, case) in cases.iter().enumerate() {
        let pac = hex(&case["pac"]);
        let stray = stray_collision_relocs(&pac);
        ppo_common::assert_json_eq!(json!(stray), case["stray"], "case {k}");
        ppo_common::assert_json_eq!(same_or_hex(without_relocs(&pac, &stray)), case["without"], "case {k}");
        for list in case["lists"].as_array().unwrap() {
            let entries: Vec<u32> = list["entries"].as_array().unwrap().iter().map(|e| e.as_u64().unwrap() as u32).collect();
            ppo_common::assert_json_eq!(same_or_hex(without_relocs(&pac, &entries)), list["out"], "case {k} {entries:?}");
        }
    }
}

/// `isMovesetHead` of each file's first `cut` bytes (0x43, 0x44, 0x48 or all of it).
#[test]
fn moveset_heads() {
    let g = golden("fighter_relocs.json");
    for (k, case) in g["movesets"].as_array().unwrap().iter().enumerate() {
        let pac = hex(&case["pac"]);
        let cut = (case["cut"].as_u64().unwrap() as usize).min(pac.len());
        assert_eq!(json!(is_moveset_head(&pac[..cut])), case["head"], "case {k}");
    }
}

fn node(v: &Value) -> Node {
    let name = v["name"].as_str().unwrap();
    match v["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(node).collect()),
        None => {
            let n = Node::file(name, hex(&v["data"]));
            if v["fragment"] == true {
                n.fragment()
            } else {
                n
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn cards() {
    let g = golden("fighter_relocs.json");
    let root = TempDir::new("golden-fighter-relocs-");
    let mask = |t: &str| t.replace(&root.str(), "<root>");
    for (i, card) in g["cards"].as_array().unwrap().iter().enumerate() {
        let tree: Vec<Node> = card["tree"].as_array().unwrap().iter().map(node).collect();
        let image = root.join(&[&format!("card{i}.raw")]);
        std::fs::write(&image, build_fat(&BuildFat { fat: 32, partitioned: true, tree })).unwrap();
        for run in card["runs"].as_array().unwrap() {
            let folder = run["folder"].as_str().unwrap();
            let logs = Arc::new(Mutex::new(Vec::<String>::new()));
            let l = logs.clone();
            let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
            let fix = fighter_reloc_fix_sync(&image, folder, Some(&push));
            let files: Vec<Value> = fix.iter().map(|f| json!({ "sdPath": f.sd_path, "data": to_hex(&f.data) })).collect();
            ppo_common::assert_json_eq!(json!(files), run["files"], "{folder}");
            let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
            ppo_common::assert_json_eq!(json!(logs), run["logs"], "{folder}");
        }
        std::fs::remove_file(&image).unwrap();
    }
    let junk = root.join(&["junk.raw"]);
    std::fs::write(&junk, vec![7u8; 4096]).unwrap();
    let images = [root.join(&["missing.raw"]), junk, root.str()];
    let errors = g["errors"].as_array().unwrap();
    assert_eq!(errors.len(), images.len());
    for (k, image) in images.iter().enumerate() {
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let l = logs.clone();
        let push = move |m: &str| l.lock().unwrap().push(m.to_owned());
        let fix = fighter_reloc_fix_sync(image, "rex_", Some(&push));
        let logs: Vec<String> = logs.lock().unwrap().iter().map(|m| mask(m)).collect();
        let quiet = fighter_reloc_fix_sync(image, "rex_", None).len();
        ppo_common::assert_json_eq!(json!({ "image": mask(image), "files": fix.len(), "logs": logs, "quiet": quiet }), errors[k]);
    }
}
