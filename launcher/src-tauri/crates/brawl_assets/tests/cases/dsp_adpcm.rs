//! DSP ADPCM and PCM sound data decoded.

use ppo_brawl_assets::formats::dsp_adpcm::{
    adpcm_byte_length, decode_dsp_adpcm, decode_pcm16_be, decode_pcm8, nibbles_to_samples, samples_to_nibbles,
};

/// One 8-byte frame: header (predictor index, scale exponent) and 14 signed nibbles.
fn frame(index: u8, scale_exp: u8, nibbles: &[i32]) -> Vec<u8> {
    assert_eq!(nibbles.len(), 14);
    let mut out = vec![(index << 4) | scale_exp];
    for i in (0..14).step_by(2) {
        out.push((((nibbles[i] & 0xf) << 4) | (nibbles[i + 1] & 0xf)) as u8);
    }
    out
}

// Coefficient pairs (4.11 fixed point): 0 = silence predictor, 1 = repeat last sample, 2 = linear extrapolation,
// 3 = half the last sample.
const COEFS: [i16; 16] = [0, 0, 2048, 0, 4096, -2048, 1024, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[test]
fn converts_nibble_counts_16_per_frame_2_of_them_header_to_samples_and_back() {
    assert_eq!(nibbles_to_samples(16), 14);
    assert_eq!(nibbles_to_samples(18), 14);
    assert_eq!(nibbles_to_samples(19), 15);
    assert_eq!(nibbles_to_samples(32), 28);
    assert_eq!(samples_to_nibbles(14), 16);
    assert_eq!(samples_to_nibbles(15), 19);
    for n in [1, 13, 14, 15, 27, 28, 1000] {
        assert_eq!(nibbles_to_samples(samples_to_nibbles(n)), n);
    }
    assert_eq!(adpcm_byte_length(15), 16);
}

#[test]
fn decodes_the_scaled_nibbles_with_the_zero_predictor() {
    let nibbles = [1, 2, 3, 4, 5, 6, 7, -8, -7, -6, -5, -4, -1, 0];
    let out = decode_dsp_adpcm(&frame(0, 2, &nibbles), 14, &COEFS, 0, 0);
    assert_eq!(out, nibbles.iter().map(|n| (n * 4) as i16).collect::<Vec<_>>());
}

#[test]
fn predicts_from_the_history_across_frames_and_from_the_initial_history() {
    let mut data = Vec::new();
    // repeat-last predictor, scale 1: a running sum of the nibbles starting from hist1 = 100
    data.extend(frame(1, 0, &[1; 14]));
    // linear extrapolation with zero residual continues the slope (+1 per sample)
    data.extend(frame(2, 0, &[0; 14]));
    let out = decode_dsp_adpcm(&data, 28, &COEFS, 100, 0);
    assert_eq!(out[..14], (0..14).map(|i| 101 + i).collect::<Vec<i16>>());
    assert_eq!(out[14..], (0..14).map(|i| 115 + i).collect::<Vec<i16>>());
}

#[test]
fn rounds_like_the_hardware_arithmetic_shift_1024_and_clamps_to_16_bits() {
    // Half the last sample: (-3 * 1024 + 1024) >> 11 = -1; (-2 * 1024 + 1024) >> 11 = -1 (floor, not truncation
    // towards 0); then (-1 * 1024 + 1024) >> 11 = 0.
    let silent = frame(3, 0, &[0; 14]);
    assert_eq!(decode_dsp_adpcm(&silent, 1, &COEFS, -3, 0), [-1]);
    assert_eq!(decode_dsp_adpcm(&silent, 3, &COEFS, -2, 0), [-1, 0, 0]);
    let loud = decode_dsp_adpcm(&frame(0, 13, &[7, -8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 3, &COEFS, 0, 0);
    assert_eq!(loud, [32767, -32768, 8192]);
}

#[test]
fn stops_at_the_end_of_the_data_and_at_the_requested_count() {
    let mut data = frame(0, 0, &[1; 14]);
    data.extend(frame(0, 0, &[2; 14]));
    assert_eq!(decode_dsp_adpcm(&data, 15, &COEFS, 0, 0).len(), 15);
    assert_eq!(decode_dsp_adpcm(&data[..12], 28, &COEFS, 0, 0).len(), 14);
}

#[test]
fn decodes_pcm8_and_big_endian_pcm16() {
    assert_eq!(decode_pcm8(&[0x00, 0x7f, 0x80, 0xff], 4), [0, 32512, -32768, -256]);
    assert_eq!(decode_pcm16_be(&[0x12, 0x34, 0xff, 0xfe, 0x80, 0x00], 3), [0x1234, -2, -32768]);
}
