//! GX texture and palette decoding.

use ppo_brawl_assets::formats::gx::{decode_gx, decode_palette, gx_format, gx_image_size, palette_format};

fn px(rgba: &[u8], w: usize, x: usize, y: usize) -> Vec<u8> {
    rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].to_vec()
}

fn be16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// `[...first, ...new Array(n).fill(fill)]`
fn with_fill(first: &[u16], n: usize, fill: u16) -> Vec<u16> {
    let mut v = first.to_vec();
    v.extend(std::iter::repeat(fill).take(n));
    v
}

#[test]
fn computes_image_sizes_from_block_geometry() {
    assert_eq!(gx_image_size(gx_format::I4, 8, 8).unwrap(), 32);
    assert_eq!(gx_image_size(gx_format::I4, 9, 8).unwrap(), 64);
    assert_eq!(gx_image_size(gx_format::RGBA8, 4, 4).unwrap(), 64);
    assert_eq!(gx_image_size(gx_format::CMPR, 4, 4).unwrap(), 32);
}

#[test]
fn i4_8x8_blocks_high_nibble_first_block_order_left_to_right() {
    let mut data = [0u8; 64];
    data[0] = 0x1f; // block 0, row 0: x0 = 0x11, x1 = 0xff
    data[4] = 0x80; // block 0, row 1: x0 = 0x88
    data[32] = 0x0c; // block 1 (x 8..15), row 0: x8 = 0, x9 = 0xcc
    let out = decode_gx(gx_format::I4, &data, 16, 8, None).unwrap();
    assert_eq!(px(&out, 16, 0, 0), [0x11, 0x11, 0x11, 0x11]);
    assert_eq!(px(&out, 16, 1, 0), [0xff, 0xff, 0xff, 0xff]);
    assert_eq!(px(&out, 16, 0, 1), [0x88, 0x88, 0x88, 0x88]);
    assert_eq!(px(&out, 16, 9, 0), [0xcc, 0xcc, 0xcc, 0xcc]);
}

#[test]
fn i8_8x4_blocks() {
    let mut data = [0u8; 64];
    data[9] = 0x42; // row 1, x 1
    data[32 + 31] = 0x99; // block 1 last pixel => (15, 3)
    let out = decode_gx(gx_format::I8, &data, 16, 4, None).unwrap();
    assert_eq!(px(&out, 16, 1, 1), [0x42, 0x42, 0x42, 0x42]);
    assert_eq!(px(&out, 16, 15, 3), [0x99, 0x99, 0x99, 0x99]);
}

#[test]
fn ia4_alpha_in_the_high_nibble_intensity_in_the_low_nibble() {
    let mut data = [0u8; 32];
    data[0] = 0xa5;
    let out = decode_gx(gx_format::IA4, &data, 8, 4, None).unwrap();
    assert_eq!(px(&out, 8, 0, 0), [0x55, 0x55, 0x55, 0xaa]);
}

#[test]
fn ia8_alpha_byte_then_intensity_byte_4x4_blocks() {
    let out = decode_gx(gx_format::IA8, &be16(&with_fill(&[0x80ff], 15, 0)), 4, 4, None).unwrap();
    assert_eq!(px(&out, 4, 0, 0), [0xff, 0xff, 0xff, 0x80]);
}

#[test]
fn rgb565() {
    let data = be16(&with_fill(&[0xf800, 0x07e0, 0x001f, 0xffff], 12, 0));
    let out = decode_gx(gx_format::RGB565, &data, 4, 4, None).unwrap();
    assert_eq!(px(&out, 4, 0, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 4, 1, 0), [0, 255, 0, 255]);
    assert_eq!(px(&out, 4, 2, 0), [0, 0, 255, 255]);
    assert_eq!(px(&out, 4, 3, 0), [255, 255, 255, 255]);
    assert_eq!(px(&out, 4, 0, 1), [0, 0, 0, 255]);
}

#[test]
fn rgb5a3_opaque_rgb555_and_translucent_argb3444() {
    let data = be16(&with_fill(&[0xfc00, 0x7f00, 0x3f00, 0x00f0], 12, 0));
    let out = decode_gx(gx_format::RGB5A3, &data, 4, 4, None).unwrap();
    assert_eq!(px(&out, 4, 0, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 4, 1, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 4, 2, 0), [255, 0, 0, 109]);
    assert_eq!(px(&out, 4, 3, 0), [0, 255, 0, 0]);
}

#[test]
fn rgba8_ar_plane_followed_by_gb_plane() {
    let mut data = [0u8; 64];
    data[0] = 0x11; // A
    data[1] = 0x22; // R
    data[32] = 0x33; // G
    data[33] = 0x44; // B
    data[30] = 0xff; // pixel 15 A
    data[31] = 0x01; // pixel 15 R
    let out = decode_gx(gx_format::RGBA8, &data, 4, 4, None).unwrap();
    assert_eq!(px(&out, 4, 0, 0), [0x22, 0x33, 0x44, 0x11]);
    assert_eq!(px(&out, 4, 3, 3), [0x01, 0, 0, 0xff]);
}

#[test]
fn c4_c8_c14x2_with_ia8_rgb565_and_rgb5a3_palettes() {
    let pal565 = decode_palette(&be16(&[0xf800, 0x07e0, 0x001f]), palette_format::RGB565, 3).unwrap();
    let mut c4 = [0u8; 32];
    c4[0] = 0x12;
    let out = decode_gx(gx_format::C4, &c4, 8, 8, Some(&pal565)).unwrap();
    assert_eq!(px(&out, 8, 0, 0), [0, 255, 0, 255]);
    assert_eq!(px(&out, 8, 1, 0), [0, 0, 255, 255]);
    assert_eq!(px(&out, 8, 2, 0), [255, 0, 0, 255]);

    let pal_ia8 = decode_palette(&be16(&[0xff10, 0x8020]), palette_format::IA8, 2).unwrap();
    let mut c8 = [0u8; 32];
    c8[8] = 1; // row 1, x 0
    let out = decode_gx(gx_format::C8, &c8, 8, 4, Some(&pal_ia8)).unwrap();
    assert_eq!(px(&out, 8, 0, 0), [0x10, 0x10, 0x10, 0xff]);
    assert_eq!(px(&out, 8, 0, 1), [0x20, 0x20, 0x20, 0x80]);

    let mut big = vec![0x8000u16; 300];
    big[257] = 0xfc00;
    let pal5a3 = decode_palette(&be16(&big), palette_format::RGB5A3, 300).unwrap();
    let c14 = be16(&with_fill(&[0xc101], 15, 0)); // index 0x0101 = 257 (top bits ignored)
    let out = decode_gx(gx_format::C14X2, &c14, 4, 4, Some(&pal5a3)).unwrap();
    assert_eq!(px(&out, 4, 0, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 4, 1, 0), [0, 0, 0, 255]);
}

#[test]
fn cmpr_four_dxt1_sub_blocks_with_big_endian_colours_both_colour_modes() {
    let mut block = [0u8; 32];
    // Sub-block 0 (top-left): red > blue => 4-colour mode; row 0 indices 0,1,2,3.
    block[0..2].copy_from_slice(&0xf800u16.to_be_bytes());
    block[2..4].copy_from_slice(&0x001fu16.to_be_bytes());
    block[4] = 0b00011011;
    // Sub-block 1 (top-right): black <= white => 3-colour mode with transparent index 3; row 0 indices 2,3,0,1.
    block[8..10].copy_from_slice(&0x0000u16.to_be_bytes());
    block[10..12].copy_from_slice(&0xffffu16.to_be_bytes());
    block[12] = 0b10110001;
    // Sub-block 3 (bottom-right): green only.
    block[24..26].copy_from_slice(&0x07e0u16.to_be_bytes());
    block[26..28].copy_from_slice(&0x0000u16.to_be_bytes());
    let out = decode_gx(gx_format::CMPR, &block, 8, 8, None).unwrap();
    assert_eq!(px(&out, 8, 0, 0), [255, 0, 0, 255]);
    assert_eq!(px(&out, 8, 1, 0), [0, 0, 255, 255]);
    assert_eq!(px(&out, 8, 2, 0), [170, 0, 85, 255]);
    assert_eq!(px(&out, 8, 3, 0), [85, 0, 170, 255]);
    assert_eq!(px(&out, 8, 4, 0), [127, 127, 127, 255]);
    assert_eq!(px(&out, 8, 5, 0), [0, 0, 0, 0]);
    assert_eq!(px(&out, 8, 6, 0), [0, 0, 0, 255]);
    assert_eq!(px(&out, 8, 7, 0), [255, 255, 255, 255]);
    assert_eq!(px(&out, 8, 7, 7), [0, 255, 0, 255]);
    // A 4x4 CMPR texture still occupies a whole 8x8 block; only the top-left quarter is visible.
    let small = decode_gx(gx_format::CMPR, &block, 4, 4, None).unwrap();
    assert_eq!(px(&small, 4, 0, 0), [255, 0, 0, 255]);
}

#[test]
fn rejects_short_data_unknown_formats_and_missing_palettes() {
    assert!(decode_gx(gx_format::I4, &[0u8; 10], 8, 8, None).is_err());
    assert!(decode_gx(7, &[0u8; 64], 4, 4, None).is_err());
    assert!(decode_gx(gx_format::C8, &[0u8; 32], 8, 4, None).is_err());
}
