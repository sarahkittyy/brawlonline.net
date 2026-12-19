//! tests/golden/inflate64.json.gz: recorded reference results for each input (the whole stream at once, and the
//! pieces handed back when it comes in pieces of each size), which the decoder must keep giving.
use std::io::Read;
use std::path::PathBuf;

use base64::Engine;
use ppo_brawlback_inflate64::{inflate64_sync, Inflate64};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn golden() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/inflate64.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn whole(stream: &[u8]) -> Value {
    match inflate64_sync(stream) {
        Ok(out) => json!({ "length": out.len(), "sha256": sha256(&out) }),
        Err(e) => json!({ "error": e.to_string(), "name": "Inflate64Error" }),
    }
}

fn pieces(stream: &[u8], size: usize) -> Value {
    let mut inflater = Inflate64::new();
    let mut handed: Vec<Vec<usize>> = Vec::new();
    let mut all: Vec<Vec<u8>> = Vec::new();
    let mut error = Value::Null;
    let mut run = || -> Result<(), String> {
        for piece in stream.chunks(size) {
            let out = inflater.push(Some(piece)).map_err(|e| e.to_string())?;
            handed.push(out.iter().map(|b| b.len()).collect());
            all.extend(out);
        }
        let out = inflater.push(None).map_err(|e| e.to_string())?;
        handed.push(out.iter().map(|b| b.len()).collect());
        all.extend(out);
        Ok(())
    };
    if let Err(e) = run() {
        error = json!(e);
    }
    let non_empty: Vec<Value> =
        handed.iter().enumerate().filter(|(_, h)| !h.is_empty()).map(|(i, h)| json!([i, h])).collect();
    json!({ "size": size, "pushes": handed.len(), "handed": non_empty, "ended": inflater.ended(), "error": error, "sha256": sha256(&all.concat()) })
}

fn b64(text: &Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(text.as_str().unwrap()).unwrap()
}

#[test]
fn every_case_as_recorded() {
    let golden = golden();
    for case in golden["cases"].as_array().unwrap() {
        assert_eq!(whole(&b64(&case["input"])), case["result"], "{}", case["name"]);
    }
}

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn the_pieces_handed_back_as_recorded() {
    let golden = golden();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/deflate64.bin");
    let fixture = std::fs::read(path).unwrap();
    for expected in golden["fixturePieces"].as_array().unwrap() {
        assert_eq!(pieces(&fixture, expected["size"].as_u64().unwrap() as usize), *expected);
    }
    for expected in golden["cutPieces"].as_array().unwrap() {
        assert_eq!(pieces(&fixture[..fixture.len() - 100], expected["size"].as_u64().unwrap() as usize), *expected);
    }
    let big = b64(&golden["big"]);
    for expected in golden["bigPieces"].as_array().unwrap() {
        assert_eq!(pieces(&big, expected["size"].as_u64().unwrap() as usize), *expected);
    }
}
