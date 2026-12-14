//! The blobs a golden script writes (_blobs.ts): cards built here with fat_image's builder from their
//! trees, patterns, and the rest as pieces of the blobs before them, zeros and base64; each checked
//! against its size and SHA-256.

use crate::common::sha;
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};
use serde_json::Value;
use std::collections::HashMap;

pub type Blobs = HashMap<String, Vec<u8>>;

pub fn data_of(spec: &Value) -> Vec<u8> {
    if let Some(p) = spec.get("pattern") {
        pattern(p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as u32)
    } else {
        vec![0; spec["zeros"].as_u64().unwrap() as usize]
    }
}

pub fn nodes_of(tree: &Value) -> Vec<Node> {
    tree.as_array()
        .unwrap()
        .iter()
        .map(|n| {
            let name = n["name"].as_str().unwrap();
            let node = if let Some(children) = n.get("children") { Node::dir(name, nodes_of(children)) } else { Node::file(name, data_of(&n["data"])) };
            if n.get("fragment").and_then(Value::as_bool) == Some(true) {
                node.fragment()
            } else {
                node
            }
        })
        .collect()
}

pub fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0u32);
    for v in text.bytes().filter_map(value) {
        bits = (bits << 6) | v;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// The blobs, in the order they were made (each made of the ones before it).
pub fn blobs_of(specs: &serde_json::Map<String, Value>) -> Blobs {
    let mut blobs: Blobs = HashMap::new();
    for (name, spec) in specs {
        let bytes = if let Some(b) = spec.get("base") {
            if let Some(fat) = b.get("fat") {
                build_fat(&BuildFat { fat: fat["fat"].as_u64().unwrap() as u8, partitioned: fat["partitioned"].as_bool().unwrap(), tree: nodes_of(&fat["tree"]) })
            } else {
                b.as_array().unwrap().iter().flat_map(data_of).collect()
            }
        } else {
            let mut out = Vec::new();
            for s in spec["segments"].as_array().unwrap() {
                if let Some(r) = s.get("ref") {
                    let src = &blobs[r.as_str().unwrap()];
                    let at = s["at"].as_u64().unwrap() as usize;
                    out.extend_from_slice(&src[at..at + s["len"].as_u64().unwrap() as usize]);
                } else if let Some(z) = s.get("zeros") {
                    out.resize(out.len() + z.as_u64().unwrap() as usize, 0);
                } else {
                    out.extend(base64(s["b64"].as_str().unwrap()));
                }
            }
            out
        };
        assert_eq!(bytes.len() as u64, spec["size"].as_u64().unwrap(), "{name}: size");
        assert_eq!(sha(&bytes), spec["sha256"].as_str().unwrap(), "{name}: bytes");
        blobs.insert(name.clone(), bytes);
    }
    blobs
}
