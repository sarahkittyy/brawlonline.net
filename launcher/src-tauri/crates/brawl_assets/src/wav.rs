//! Minimal RIFF WAVE (PCM 16-bit little-endian) writer and reader.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js::{latin1_slice, put_i16le, read_i16le, read_u16le, read_u32le, Error, Result};

/// Node's `buf.writeUInt32LE(value)` / `writeUInt16LE(value)`: the bytes of a number in range (its whole part;
/// NaN is 0), and Node's error for one that is not.
fn checked_uint(value: f64, max: u32) -> Result<u32> {
    if value > max as f64 || value < 0.0 {
        // Node's ERR_OUT_OF_RANGE: String(value), with separators for a whole number past 2^32
        // (addNumericalSeparator, which also cuts 1e+21 to "1e_+21"); util.inspect (String's text
        // here: -0 is never out of range) for any other. Rust's `{}` writes -1e-7 as -0.0000001.
        let text = crate::js::number_to_string(value);
        let received = if value.is_finite() && value.fract() == 0.0 && value.abs() > 4294967296.0 {
            let start = usize::from(text.starts_with('-'));
            let mut i = text.len();
            let mut rest = String::new();
            while i >= start + 4 {
                rest = format!("_{}{rest}", &text[i - 3..i]);
                i -= 3;
            }
            format!("{}{rest}", &text[..i])
        } else {
            text
        };
        return Err(Error::range(format!(
            "The value of \"value\" is out of range. It must be >= 0 and <= {max}. Received {received}"
        )));
    }
    Ok(crate::js::to_uint32(value))
}

/// Interleaves the channels into a 44-byte-header PCM16 WAV file. Channels shorter than the longest are padded.
/// `sample_rate` is a JavaScript number (formats/rwsd DecodedSound).
pub fn encode_wav(sample_rate: f64, channels: &[Vec<i16>]) -> Result<Vec<u8>> {
    let n = channels.len();
    if n == 0 {
        return Err(Error::new("WAV: no channels"));
    }
    let frames = channels.iter().map(|c| c.len()).max().unwrap_or(0);
    let data_len = frames * n * 2;
    let mut out = vec![0u8; 44 + data_len];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&checked_uint(36.0 + data_len as f64, u32::MAX)?.to_le_bytes());
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    out[22..24].copy_from_slice(&(checked_uint(n as f64, 0xffff)? as u16).to_le_bytes());
    out[24..28].copy_from_slice(&checked_uint(sample_rate, u32::MAX)?.to_le_bytes());
    out[28..32].copy_from_slice(&checked_uint(sample_rate * n as f64 * 2.0, u32::MAX)?.to_le_bytes()); // byte rate
    out[32..34].copy_from_slice(&(checked_uint(n as f64 * 2.0, 0xffff)? as u16).to_le_bytes()); // block align
    out[34..36].copy_from_slice(&16u16.to_le_bytes()); // bits per sample
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&checked_uint(data_len as f64, u32::MAX)?.to_le_bytes());
    let mut p = 44;
    for i in 0..frames {
        for channel in channels {
            put_i16le(&mut out, channel.get(i).copied().unwrap_or(0), p);
            p += 2;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedWav {
    pub sample_rate: u32,
    pub channels: Vec<Vec<i16>>,
}

/// Reads a PCM16 WAV file (as written by encode_wav; skips unknown chunks).
pub fn decode_wav(buf: &[u8]) -> Result<DecodedWav> {
    if latin1_slice(buf, 0, 4) != "RIFF" || latin1_slice(buf, 8, 12) != "WAVE" {
        return Err(Error::new("WAV: not a RIFF WAVE file"));
    }
    let mut p: i64 = 12;
    // channels, sampleRate, bits
    let mut fmt: Option<(u16, u32, u16)> = None;
    while p + 8 <= buf.len() as i64 {
        let id = latin1_slice(buf, p, p + 4);
        let len = read_u32le(buf, p + 4)? as i64;
        let body = p + 8;
        if id == "fmt " {
            if read_u16le(buf, body)? != 1 {
                return Err(Error::new("WAV: not PCM"));
            }
            fmt = Some((read_u16le(buf, body + 2)?, read_u32le(buf, body + 4)?, read_u16le(buf, body + 14)?));
        } else if id == "data" {
            let Some((channel_count, sample_rate, 16)) = fmt else {
                return Err(Error::new("WAV: expected 16-bit PCM"));
            };
            if channel_count == 0 {
                // No channels: `len / 0` frames. Not a number for an empty chunk (no frames); for any other the
                // original counts Infinity frames, none of which has a channel to read: it never returns, and keeps
                // its thread busy. So here (PORT_NOTES.md, "Looks wrong in the original").
                if len == 0 {
                    return Ok(DecodedWav { sample_rate, channels: Vec::new() });
                }
                loop {
                    std::hint::spin_loop();
                }
            }
            let channel_count = channel_count as i64;
            let frames = len / (channel_count * 2);
            // Filled as it is read: a length the file does not have ends at the first sample past its end, with
            // nothing as large as the length names ever asked for.
            let mut channels: Vec<Vec<i16>> = (0..channel_count).map(|_| Vec::new()).collect();
            for i in 0..frames {
                for c in 0..channel_count {
                    channels[c as usize].push(read_i16le(buf, body + (i * channel_count + c) * 2)?);
                }
            }
            return Ok(DecodedWav { sample_rate, channels });
        }
        p = body + len + (len & 1);
    }
    Err(Error::new("WAV: no data chunk"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Node's `Buffer.alloc(4).writeUInt32LE(v)` message for each value, after "Received ".
    #[test]
    fn an_out_of_range_value_is_named_as_node_names_it() {
        for (value, node) in [
            (4294967296.5, "4294967296.5"),
            (1e21, "1e_+21"),
            (5e21, "5e_+21"),
            (-1e-7, "-1e-7"),
            (-4294967297.0, "-4_294_967_297"),
            (12345678901.0, "12_345_678_901"),
            (-1.5, "-1.5"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            let message = checked_uint(value, u32::MAX).unwrap_err().message;
            assert_eq!(message, format!("The value of \"value\" is out of range. It must be >= 0 and <= 4294967295. Received {node}"), "{value:e}");
        }
        assert_eq!(checked_uint(4294967295.0, u32::MAX).unwrap(), u32::MAX);
    }
}
