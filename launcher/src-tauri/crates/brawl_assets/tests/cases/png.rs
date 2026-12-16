//! PNG writing and reading.

use std::io::Read;

use ppo_brawl_assets::js::{latin1_slice, read_u32be};
use ppo_brawl_assets::png::{crc32, decode_png, encode_png, PNG_SIGNATURE};

#[test]
fn computes_the_standard_crc_32() {
    assert_eq!(crc32(b"123456789", 0), 0xcbf43926);
    assert_eq!(crc32(b"IEND", 0), 0xae426082);
}

#[test]
fn writes_valid_chunks_that_zlib_and_the_crc_check_accept() {
    let w = 3u32;
    let h = 2u32;
    let rgba: [u8; 24] = [255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let png = encode_png(w, h, &rgba).unwrap();
    assert_eq!(png[..8], PNG_SIGNATURE);
    // Walk chunks manually.
    let mut off: i64 = 8;
    let mut types: Vec<String> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    while off < png.len() as i64 {
        let len = read_u32be(&png, off).unwrap() as i64;
        let kind = latin1_slice(&png, off + 4, off + 8);
        types.push(kind.clone());
        assert_eq!(
            read_u32be(&png, off + 8 + len).unwrap(),
            crc32(&png[(off + 4) as usize..(off + 8 + len) as usize], 0)
        );
        if kind == "IHDR" {
            assert_eq!(read_u32be(&png, off + 8).unwrap(), w);
            assert_eq!(read_u32be(&png, off + 12).unwrap(), h);
            assert_eq!([png[off as usize + 16], png[off as usize + 17]], [8, 6]);
        }
        if kind == "IDAT" {
            idat.extend_from_slice(&png[(off + 8) as usize..(off + 8 + len) as usize]);
        }
        off += 12 + len;
    }
    assert_eq!(types, ["IHDR", "IDAT", "IEND"]);
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&idat[..]).read_to_end(&mut raw).unwrap();
    assert_eq!(raw.len() as u32, (w * 4 + 1) * h);
    assert_eq!(raw[0], 0);
    assert_eq!(raw[1..5], [255, 0, 0, 255]);
    assert_eq!(decode_png(&png).unwrap().rgba, rgba);
}

#[test]
fn rejects_mismatched_buffer_sizes() {
    assert!(encode_png(2, 2, &[0u8; 3]).is_err());
}
