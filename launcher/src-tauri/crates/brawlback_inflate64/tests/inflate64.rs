//! Deflate64 streams and plain deflate streams the decoder must unpack, and the broken ones it must refuse.
use std::path::PathBuf;

use ppo_brawlback_inflate64::{inflate64_sync, Inflate64};
use sha2::{Digest, Sha256};

// fixtures/deflate64.bin: a zip entry 7-Zip packed with Deflate64 (`7z a -tzip -mm=Deflate64 -mx=9`) out of 545,954
// bytes made to need what Deflate64 adds: 20,000 random bytes again 35,000 bytes on (a distance past 32 KiB),
// 300,000 zero bytes and 70,000 "x" (lengths past 258), and text.
fn fixture() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/deflate64.bin");
    std::fs::read(path).unwrap()
}
const SIZE: usize = 545_954;
const SHA256: &str = "4ffe6070427561cb5bc8aaeeb4d2241c83835e2ef054524c2bd1ac0f27aed0a2";

fn sha256(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

#[test]
fn unpacks_what_7_zip_packed_with_deflate64() {
    let out = inflate64_sync(&fixture()).unwrap();
    assert_eq!(out.len(), SIZE);
    assert_eq!(sha256(&out), SHA256);
}

#[test]
fn unpacks_the_same_whatever_pieces_the_stream_comes_in() {
    let fixture = fixture();
    for size in [1usize, 3, 7, 1000, 65537] {
        let mut inflater = Inflate64::new();
        let mut out: Vec<Vec<u8>> = Vec::new();
        for piece in fixture.chunks(size) {
            out.extend(inflater.push(Some(piece)).unwrap());
        }
        out.extend(inflater.push(None).unwrap());
        assert!(inflater.ended());
        assert_eq!(sha256(&out.concat()), SHA256);
    }
}

#[test]
fn reads_stored_and_fixed_code_blocks_plain_deflate_without_length_258_is_deflate64_too() {
    use std::io::Write;
    let data: Vec<u8> = (0..140_000u32).map(|i| ((i * 31 + (i >> 8)) & 255) as u8).collect();
    let mut stored = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::none());
    stored.write_all(&data).unwrap();
    assert_eq!(inflate64_sync(&stored.finish().unwrap()).unwrap(), data);
    // Words in a random order: no match comes near 258 bytes. (flate2 cannot ask for Z_FIXED: the stream
    // Node's zlib wrote for these words is in the golden file, case "fixed"; this one is level 1.)
    let mut seed: u32 = 1120;
    let mut next = || {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        seed >> 16
    };
    let words: Vec<&str> = (0..5000).map(|_| ["ab", "cd", "efg", "hij"][(next() & 3) as usize]).collect();
    let words = words.join(" ").into_bytes();
    let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&words).unwrap();
    assert_eq!(inflate64_sync(&packed.finish().unwrap()).unwrap(), words);
}

#[test]
fn refuses_a_stream_that_ends_early_or_is_damaged() {
    let fixture = fixture();
    assert!(inflate64_sync(&fixture[..fixture.len() - 100]).is_err());
    let mut damaged = fixture.clone();
    damaged[0] |= 6; // a block of type 3
    assert!(inflate64_sync(&damaged).is_err());
}

#[test]
fn is_a_stream_too() {
    // createInflate64(): pieces through `push`, the end through `flush`.
    let fixture = fixture();
    let mut inflater = Inflate64::new();
    let mut out = inflater.push(Some(&fixture[..10_000])).unwrap();
    out.extend(inflater.push(Some(&fixture[10_000..])).unwrap());
    out.extend(inflater.flush().unwrap());
    assert_eq!(sha256(&out.concat()), SHA256);
    // A stream without its last block: flush says so.
    let mut cut = Inflate64::new();
    cut.push(Some(&fixture[..100])).unwrap();
    assert_eq!(cut.flush().unwrap_err().to_string(), "The packed data ended early.");
}
