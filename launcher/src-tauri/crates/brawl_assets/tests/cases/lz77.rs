//! LZ77, extended LZ77 and run-length compression.

use ppo_brawl_assets::formats::lz77::{compress_lz77, decompress, detect_compression, CompressionKind};
use ppo_brawl_assets::js::{latin1, to_uint32};

#[test]
fn decodes_a_hand_built_type_0x10_stream() {
    // "abc" literals, then a back-reference of length 9 at distance 3, then "X".
    let src = [0x10, 0x0d, 0x00, 0x00, 0x10, 0x61, 0x62, 0x63, 0x60, 0x02, 0x58];
    assert_eq!(detect_compression(&src), Some(CompressionKind::Lz77));
    assert_eq!(detect_compression(&src).unwrap().name(), "lz77");
    assert_eq!(latin1(&decompress(&src).unwrap()), "abcabcabcabcX");
}

#[test]
fn decodes_a_hand_built_type_0x11_stream_3_byte_and_4_byte_back_references() {
    // "abc" + 20 copied bytes (indicator 0: length - 0x11 = 3) + "X"
    let short = [0x11, 0x18, 0x00, 0x00, 0x10, 0x61, 0x62, 0x63, 0x00, 0x30, 0x02, 0x58];
    assert_eq!(detect_compression(&short), Some(CompressionKind::Lz77Ext));
    assert_eq!(detect_compression(&short).unwrap().name(), "lz77ext");
    assert_eq!(latin1(&decompress(&short).unwrap()), "abc".repeat(7) + "ab" + "X");
    // "z" + 0x111 + 1 copied bytes (indicator 1: length - 0x111 = 1), distance 1
    let total: usize = 1 + 0x112;
    let long = [0x11, (total & 0xff) as u8, (total >> 8) as u8, 0x00, 0x40, 0x7a, 0x10, 0x00, 0x10, 0x00];
    assert_eq!(decompress(&long).unwrap(), vec![0x7a; total]);
}

#[test]
fn decodes_2_byte_back_references_in_the_extended_format() {
    // "ab" then indicator 3 => length 4, distance 2 => "ababab"
    let src = [0x11, 0x06, 0x00, 0x00, 0x20, 0x61, 0x62, 0x30, 0x01];
    assert_eq!(latin1(&decompress(&src).unwrap()), "ababab");
}

#[test]
fn decodes_run_length_0x30_streams() {
    let src = [0x30, 0x07, 0x00, 0x00, 0x82, 0x7a, 0x01, 0x41, 0x42];
    assert_eq!(latin1(&decompress(&src).unwrap()), "zzzzzAB");
}

#[test]
fn reads_the_8_byte_header_used_for_sizes_above_24_bits() {
    let src = [0x10, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x41, 0x42, 0x43];
    assert_eq!(latin1(&decompress(&src).unwrap()), "ABC");
}

#[test]
fn round_trips_through_the_greedy_compressors() {
    let mut data: Vec<u8> = Vec::new();
    let mut seed: u32 = 1234;
    for i in 0..6000u32 {
        // The product is a JavaScript number: past 2^53 it is rounded before the `>>> 0`.
        seed = to_uint32(seed as f64 * 1103515245.0 + 12345.0);
        data.push(if i % 700 < 350 { ((seed >> 24) & 0x0f) as u8 } else { (i & 0xff) as u8 });
    }
    data.extend(vec![7u8; 5000]);
    for ext in [false, true] {
        let c = compress_lz77(&data, ext);
        assert!(c.len() < data.len());
        assert_eq!(decompress(&c).unwrap(), data);
    }
}

#[test]
fn rejects_truncated_input_and_bad_back_references() {
    assert!(decompress(&[0x10, 0x10, 0x00, 0x00, 0x00, 0x41]).is_err());
    assert!(decompress(&[0x10, 0x05, 0x00, 0x00, 0x80, 0x20, 0x05]).is_err());
    assert_eq!(detect_compression(b"ARC\0"), None);
}
