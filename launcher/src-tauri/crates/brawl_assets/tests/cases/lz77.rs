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

/// The longest match of all, the nearest of those as long, looked for one place at a time.
fn longest(data: &[u8], pos: usize, max_len: usize) -> (usize, usize) {
    let mut best = (0, 0);
    for cand in (pos.saturating_sub(0x1000)..pos).rev() {
        let l = (0..max_len.min(data.len() - pos)).take_while(|&l| data[cand + l] == data[pos + l]).count();
        if l > best.0 {
            best = (l, pos - cand);
        }
    }
    best
}

#[test]
fn the_compressor_takes_the_longest_match_at_every_place() {
    // Few different bytes, repeats at the window's edge (0x1000), a long run, one to the end.
    let mut seed = 7u32;
    let mut noise = |n: usize, of: u32| -> Vec<u8> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((seed >> 16) % of) as u8
            })
            .collect()
    };
    let block = noise(0x1000, 251);
    let mut data = [block.clone(), block.clone(), vec![9], block, noise(3000, 3)].concat();
    data.extend(vec![0u8; 3000]);
    data.extend(noise(500, 2));
    data.extend(vec![0u8; 2500]);
    let packed = compress_lz77(&data, true);
    assert_eq!(decompress(&packed).unwrap(), data);
    let (mut at, mut pos) = (4, 0);
    while pos < data.len() {
        let flags = packed[at];
        at += 1;
        for bit in (0..8).rev() {
            if pos >= data.len() {
                break;
            }
            let best = longest(&data, pos, 0x10110);
            if flags >> bit & 1 == 0 {
                assert!(best.0 < 3, "a match of {} missed at {pos}", best.0);
                (at, pos) = (at + 1, pos + 1);
                continue;
            }
            let b = |i: usize| packed[at + i] as usize;
            let (len, low, size) = match b(0) >> 4 {
                0 => ((b(0) & 15) << 4 | b(1) >> 4, 1, 3),
                1 => ((b(0) & 15) << 12 | b(1) << 4 | b(2) >> 4, 2, 4),
                n => (n, 0, 2),
            };
            let len = len + [1, 0x11, 0x111][low];
            assert_eq!((len, ((b(low) & 15) << 8 | b(low + 1)) + 1), best, "at {pos}");
            (at, pos) = (at + size, pos + len);
        }
    }
}

#[test]
fn rejects_truncated_input_and_bad_back_references() {
    assert!(decompress(&[0x10, 0x10, 0x00, 0x00, 0x00, 0x41]).is_err());
    assert!(decompress(&[0x10, 0x05, 0x00, 0x00, 0x80, 0x20, 0x05]).is_err());
    assert_eq!(detect_compression(b"ARC\0"), None);
}
