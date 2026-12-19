//! src/deflate.rs gives the bytes of Node's `zlib.deflateSync(data, { level: 9 })` (tests/golden/deflate.json).

use crate::common;
use ppo_brawl_assets::deflate::deflate_sync_level9;

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn deflate_gives_the_bytes_of_nodes_zlib() {
    let golden = common::golden("deflate.json");
    let cases = golden["cases"].as_array().unwrap();
    assert!(cases.len() > 400);
    let mut wrong = Vec::new();
    for case in cases {
        let kind = case["kind"].as_u64().unwrap() as u32;
        let n = case["n"].as_u64().unwrap() as usize;
        let seed = case["seed"].as_u64().unwrap() as u32;
        let z = deflate_sync_level9(&common::gen(kind, n, seed));
        if let Some(hex) = case["hex"].as_str() {
            assert_eq!(common::hex(&z), hex, "kind {kind} n {n} seed {seed}");
        }
        if z.len() as u64 != case["size"].as_u64().unwrap() || common::sha256(&z) != case["sha256"].as_str().unwrap() {
            wrong.push(format!("kind {kind} n {n} seed {seed}: {} bytes, Node {}", z.len(), case["size"]));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}
