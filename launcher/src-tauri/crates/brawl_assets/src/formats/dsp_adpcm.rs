//! Nintendo GameCube/Wii DSP-ADPCM (4-bit) decoding.
//!
//! The samples come in 8-byte frames: one header byte (high nibble: index of the coefficient pair, low nibble: scale
//! exponent) and 14 signed 4-bit samples. Each sample is predicted from the two previous output samples:
//!   out = ((nibble << scale) << 11 + 1024 + c1 * hist1 + c2 * hist2) >> 11, clamped to int16
//! with (c1, c2) = coefs[2 * index], coefs[2 * index + 1] (16 coefficients per channel, from the ADPCM info block).
//!
//! Sizes are often given in "nibbles", counting the header nibbles too: 16 nibbles per frame for 14 samples.
//!
//! References: BrawlLib (BrawlCrate, GPL-3.0) BrawlLib/Internal/Audio/ADPCMState.cs; the DSPADPCM section of the
//! GameCube SDK documentation as summarised on https://wiki.tockdom.com/wiki/BRSTM_(File_Format).
//
// SPDX-License-Identifier: GPL-3.0-or-later

pub const SAMPLES_PER_FRAME: u64 = 14;
pub const BYTES_PER_FRAME: u64 = 8;
pub const NIBBLES_PER_FRAME: u64 = 16;

/// Converts a DSP-ADPCM nibble count (headers included) to a sample count.
pub fn nibbles_to_samples(nibbles: u64) -> u64 {
    let frames = nibbles / NIBBLES_PER_FRAME;
    let rest = nibbles % NIBBLES_PER_FRAME;
    frames * SAMPLES_PER_FRAME + rest.saturating_sub(2)
}

/// Converts a sample count to the nibble count that addresses it.
pub fn samples_to_nibbles(samples: u64) -> u64 {
    let frames = samples / SAMPLES_PER_FRAME;
    let rest = samples % SAMPLES_PER_FRAME;
    frames * NIBBLES_PER_FRAME + if rest != 0 { rest + 2 } else { 0 }
}

/// Bytes needed to hold `samples` samples.
pub fn adpcm_byte_length(samples: u64) -> u64 {
    samples.div_ceil(SAMPLES_PER_FRAME) * BYTES_PER_FRAME
}

fn clamp16(v: f64) -> f64 {
    if v > 32767.0 {
        32767.0
    } else if v < -32768.0 {
        -32768.0
    } else {
        v
    }
}

/// Decodes `sample_count` samples from `data` (starting at its first frame). Stops early if the data runs out, so the
/// result may be shorter than requested. `coefs`: 16 signed coefficients (8 pairs); `hist1`, `hist2`: the initial
/// history (most recent sample first), usually 0.
pub fn decode_dsp_adpcm(data: &[u8], sample_count: u64, coefs: &[i16], hist1: i16, hist2: i16) -> Vec<i16> {
    let available = (data.len() as u64 / BYTES_PER_FRAME) * SAMPLES_PER_FRAME;
    let n = sample_count.min(available) as usize;
    let mut out = vec![0i16; n];
    // Plain arithmetic in doubles (no int32 overflow); floor division matches the C right shift. A coefficient
    // that is not there is `undefined`: the sum is NaN, and so is every sample after it (0 in the Int16Array).
    let coef = |i: usize| coefs.get(i).map(|&c| c as f64).unwrap_or(f64::NAN);
    let mut h1 = hist1 as f64;
    let mut h2 = hist2 as f64;
    let mut o = 0usize;
    let mut f = 0usize;
    while o < n {
        let base = f * BYTES_PER_FRAME as usize;
        let header = data[base];
        let scale = (1u32 << (header & 0x0f)) as f64;
        let index = ((header >> 4) & 0x07) as usize;
        let c1 = coef(index * 2);
        let c2 = coef(index * 2 + 1);
        let mut i = 0usize;
        while i < SAMPLES_PER_FRAME as usize && o < n {
            let byte = data[base + 1 + (i >> 1)];
            let mut nib = if i & 1 != 0 { (byte & 0x0f) as i32 } else { (byte >> 4) as i32 };
            if nib >= 8 {
                nib -= 16;
            }
            let s = clamp16(((nib as f64 * scale * 2048.0 + 1024.0 + c1 * h1 + c2 * h2) / 2048.0).floor());
            out[o] = if s.is_nan() { 0 } else { s as i16 };
            o += 1;
            h2 = h1;
            h1 = s;
            i += 1;
        }
        f += 1;
    }
    out
}

/// Signed 8-bit PCM to 16-bit.
pub fn decode_pcm8(data: &[u8], sample_count: u64) -> Vec<i16> {
    let n = sample_count.min(data.len() as u64) as usize;
    (0..n).map(|i| (data[i] as i8 as i16) * 256).collect()
}

/// Big-endian signed 16-bit PCM.
pub fn decode_pcm16_be(data: &[u8], sample_count: u64) -> Vec<i16> {
    let n = sample_count.min(data.len() as u64 / 2) as usize;
    (0..n).map(|i| i16::from_be_bytes([data[i * 2], data[i * 2 + 1]])).collect()
}
