//! fat32's read_file_head against tests/golden/file_head.json (main's 7518f791f `FatImage.readFileHead`).

use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};
use serde_json::{json, Value};

use crate::common::{digest, golden, unhex};

fn node(s: &Value) -> Node {
    let name = s["name"].as_str().unwrap();
    let n = match s["children"].as_array() {
        Some(children) => Node::dir(name, children.iter().map(node).collect()),
        None => Node::file(name, pattern(s["size"].as_u64().unwrap() as usize, s["seed"].as_u64().unwrap() as u32)),
    };
    let n = if s["fragment"] == true { n.fragment() } else { n };
    if s["lowerCase"] == true {
        n.lower_case()
    } else {
        n
    }
}

#[test]
fn file_heads() {
    let g = golden("file_head.json");
    let tree: Vec<&Value> = g["tree"].as_array().unwrap().iter().collect();
    for case in g["cases"].as_array().unwrap() {
        let fat = case["fat"].as_u64().unwrap() as u8;
        let partitioned = case["partitioned"] == true;
        let mut img = build_fat(&BuildFat { fat, partitioned, tree: tree.iter().map(|s| node(s)).collect() });
        if let Some(patch) = case["patch"].as_object() {
            let at = patch["at"].as_u64().unwrap() as usize;
            let bytes = unhex(patch["hex"].as_str().unwrap());
            img[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        let mut image = FatImage::from_reader(BufferReader::new(img)).unwrap();
        let reads = case["reads"].as_array().unwrap();
        assert_eq!(reads.len(), 18 * 16);
        for read in reads {
            let (path, length) = (read[0].as_str().unwrap(), read[1].as_i64().unwrap());
            let got = match image.read_file_head(path, length) {
                Ok(b) => json!({ "ok": digest(&b) }),
                Err(e) => json!({ "error": e.message }),
            };
            assert_eq!(got, read[2], "FAT{fat} partitioned {partitioned} patched {} {path} {length}", !case["patch"].is_null());
        }
    }
}
