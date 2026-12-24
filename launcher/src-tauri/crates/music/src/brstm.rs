//! BRSTM, the game's streamed songs: DSP-ADPCM written ([`encode`]) and read ([`Brstm`]).
//! The layout: https://wiki.tockdom.com/wiki/BRSTM_(File_Format). Checked against P+'s own songs
//! (docs/design/music.md §3).

use ppo_brawl_assets::formats::dsp_adpcm::{decode_dsp_adpcm, decode_pcm16_be};

/// Samples in a block; a loop can only start at a block.
pub const BLOCK_SAMPLES: usize = 14336;
const BLOCK_BYTES: usize = 0x2000;
const FRAME: usize = 14;

/// 16-bit sound, a `Vec` a channel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub channels: Vec<Vec<i16>>,
}

impl Pcm {
    pub fn len(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The eight predictors of a channel: the best 2-tap one of each frame, gathered into 8 groups.
fn predictors(x: &[i16]) -> [i16; 16] {
    let mut best: Vec<[f64; 2]> = vec![];
    for f in (2..x.len().saturating_sub(FRAME)).step_by(FRAME) {
        let (mut a, mut b, mut c, mut d, mut e) = (0f64, 0f64, 0f64, 0f64, 0f64);
        for i in f..f + FRAME {
            let (s, p, q) = (f64::from(x[i]), f64::from(x[i - 1]), f64::from(x[i - 2]));
            a += p * p;
            b += p * q;
            c += q * q;
            d += s * p;
            e += s * q;
        }
        let det = a * c - b * b;
        // (Near silence, or a frame that says nothing about the second tap.)
        if a < 5000.0 || det.abs() < 1e-3 * a * c {
            continue;
        }
        let (k1, k2) = ((d * c - e * b) / det, (e * a - d * b) / det);
        if k1.abs() < 2.0 && k2.abs() < 1.0 {
            best.push([k1, k2]);
        }
    }
    let mut groups = [[0.0, 0.0], [0.9, 0.0], [1.3, -0.4], [1.6, -0.7], [1.8, -0.85], [1.9, -0.95], [1.95, -0.97], [0.5, 0.3]];
    let away = |p: &[f64; 2], q: &[f64; 2]| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
    for _ in 0..20 {
        let mut sums = [[0f64; 3]; 8];
        for p in &best {
            let near = (0..8).min_by(|&i, &j| away(p, &groups[i]).total_cmp(&away(p, &groups[j]))).unwrap_or(0);
            sums[near][0] += p[0];
            sums[near][1] += p[1];
            sums[near][2] += 1.0;
        }
        for (g, s) in groups.iter_mut().zip(sums) {
            if s[2] > 0.0 {
                *g = [s[0] / s[2], s[1] / s[2]];
            }
        }
    }
    let mut out = [0i16; 16];
    for (i, g) in groups.iter().enumerate() {
        for (j, k) in g.iter().enumerate() {
            out[i * 2 + j] = (k * 2048.0).round().clamp(-32768.0, 32767.0) as i16;
        }
    }
    out
}

/// One frame (14 samples, 8 bytes) with the predictor and scale nearest to it. `hist`: the two samples
/// before it as the game decodes them, the later one first.
fn encode_frame(x: &[i16], hist: &mut (i32, i32), coefs: &[i16; 16]) -> [u8; 8] {
    let mut best = (i64::MAX, [0u8; 8], (0, 0));
    for p in 0..8 {
        let (c1, c2) = (i32::from(coefs[p * 2]), i32::from(coefs[p * 2 + 1]));
        let (mut most, mut a, mut b) = (0i32, hist.0, hist.1);
        for &s in x {
            most = most.max((i32::from(s) - ((c1 * a + c2 * b) >> 11)).abs());
            b = a;
            a = i32::from(s);
        }
        let mut scale: i32 = 0;
        while scale < 12 && (most >> scale) > 7 {
            scale += 1;
        }
        for scale in (scale - 1).max(0)..=(scale + 1).min(12) {
            let (mut a, mut b, mut err, mut out) = (hist.0, hist.1, 0i64, [0u8; 8]);
            out[0] = (p as u8) << 4 | scale as u8;
            let step = 2048 << scale;
            for (i, &s) in x.iter().enumerate() {
                let guess = c1 * a + c2 * b;
                let off = i32::from(s) * 2048 - guess;
                // (To the nearest step, a half away from zero.)
                let n = ((off.abs() + step / 2) >> (11 + scale)) * off.signum();
                let n = n.clamp(-8, 7);
                let got = ((guess + n * step + 1024) >> 11).clamp(-32768, 32767);
                err += i64::from(i32::from(s) - got).pow(2);
                // (Worse than the best already: most are, after a few samples.)
                if err >= best.0 {
                    break;
                }
                b = a;
                a = got;
                let nibble = (n & 15) as u8;
                out[1 + i / 2] |= if i % 2 == 0 { nibble << 4 } else { nibble };
            }
            if err < best.0 {
                best = (err, out, (a, b));
            }
        }
    }
    *hist = best.2;
    best.1
}

struct Channel {
    coefs: [i16; 16],
    data: Vec<u8>,
    /// The history at the start of each block.
    hists: Vec<(i32, i32)>,
}

fn encode_channel(x: &[i16]) -> Channel {
    let coefs = predictors(x);
    let (mut hist, mut data, mut hists) = ((0, 0), Vec::with_capacity(x.len() * 8 / FRAME + 8), vec![]);
    for (i, frame) in x.chunks(FRAME).enumerate() {
        if i % (BLOCK_SAMPLES / FRAME) == 0 {
            hists.push(hist);
        }
        data.extend(encode_frame(frame, &mut hist, &coefs));
    }
    Channel { coefs, data, hists }
}

/// `x` with its loop from sample `start` moved to where a block starts: the loop's length and seam
/// stay exact, the samples after its start are played once more before it.
fn align_loop(x: &Pcm, start: usize) -> (Pcm, usize) {
    let by = start.next_multiple_of(BLOCK_SAMPLES) - start;
    let mut out = x.clone();
    for c in &mut out.channels {
        // (A loop shorter than the move goes round more than once.)
        for i in 0..by {
            c.push(c[start + i]);
        }
    }
    (out, start + by)
}

/// The song as a BRSTM. `looped`: goes back to this sample at its end.
pub fn encode(pcm: &Pcm, looped: Option<usize>) -> Result<Vec<u8>, String> {
    let ch = pcm.channels.len();
    if pcm.is_empty() || !(1..=2).contains(&ch) || pcm.rate > 48000 || looped.is_some_and(|s| s >= pcm.len()) {
        return Err("This is no song.".into());
    }
    let (pcm, start) = match looped {
        Some(s) => align_loop(pcm, s),
        None => (pcm.clone(), 0),
    };
    let done: Vec<Channel> = std::thread::scope(|s| {
        let running: Vec<_> = pcm.channels.iter().map(|c| s.spawn(move || encode_channel(c))).collect();
        running.into_iter().map(|t| t.join().expect("the encoder")).collect()
    });
    let n = pcm.len();
    let blocks = n.div_ceil(BLOCK_SAMPLES);
    let last_samples = n - (blocks - 1) * BLOCK_SAMPLES;
    let last_bytes = last_samples.div_ceil(FRAME) * 8;
    let last_padded = last_bytes.next_multiple_of(32);

    let be = |v: &mut Vec<u8>, x: usize| v.extend((x as u32).to_be_bytes());
    let be2 = |v: &mut Vec<u8>, x: i32| v.extend((x as u16).to_be_bytes());
    // HEAD: three parts, their places counted from after its first 8 bytes.
    let (p1, p2, p3) = (0x18, 0x18 + 0x34, 0x18 + 0x34 + 0x18);
    let info = p3 + 4 + 8 * ch;
    let head_len = (8 + info + ch * 0x38).next_multiple_of(32);
    let adpc_len = (8 + blocks * ch * 4).next_multiple_of(32);
    let data_at = 0x40 + head_len + adpc_len;
    let mut head = b"HEAD".to_vec();
    be(&mut head, head_len);
    for p in [p1, p2, p3] {
        be(&mut head, 0x0100_0000);
        be(&mut head, p);
    }
    head.extend([2, u8::from(looped.is_some()), ch as u8, 0]);
    be2(&mut head, pcm.rate as i32);
    be2(&mut head, 0);
    for x in [start, n, data_at + 0x20, blocks, BLOCK_BYTES, BLOCK_SAMPLES, last_bytes, last_samples, last_padded, BLOCK_SAMPLES, 4] {
        be(&mut head, x);
    }
    // One track of all channels.
    head.extend([1, 1, 0, 0]);
    be(&mut head, 0x0101_0000);
    be(&mut head, p2 + 12);
    head.extend([0x7f, 0x40, 0, 0]);
    be(&mut head, 0);
    head.extend([ch as u8, 0, (ch - 1) as u8, 0]);
    head.extend([ch as u8, 0, 0, 0]);
    for c in 0..ch {
        be(&mut head, 0x0100_0000);
        be(&mut head, info + c * 0x38);
    }
    for (c, of) in done.iter().enumerate() {
        be(&mut head, 0x0100_0000);
        be(&mut head, info + c * 0x38 + 8);
        for k in of.coefs {
            be2(&mut head, i32::from(k));
        }
        let hist = of.hists[start / BLOCK_SAMPLES];
        for v in [0, i32::from(of.data[0]), 0, 0, i32::from(of.data[start / FRAME * 8]), hist.0, hist.1, 0] {
            be2(&mut head, v);
        }
    }
    head.resize(head_len, 0);
    let mut adpc = b"ADPC".to_vec();
    be(&mut adpc, adpc_len);
    for b in 0..blocks {
        for of in &done {
            be2(&mut adpc, of.hists[b].0);
            be2(&mut adpc, of.hists[b].1);
        }
    }
    adpc.resize(adpc_len, 0);

    let data_len = 0x20 + ((blocks - 1) * BLOCK_BYTES + last_padded) * ch;
    let mut out = Vec::with_capacity(data_at + data_len);
    out.extend(b"RSTM");
    be(&mut out, 0xFEFF_0100);
    be(&mut out, data_at + data_len);
    be2(&mut out, 0x40);
    be2(&mut out, 2);
    for x in [0x40, head_len, 0x40 + head_len, adpc_len, data_at, data_len] {
        be(&mut out, x);
    }
    out.resize(0x40, 0);
    out.extend(head);
    out.extend(adpc);
    out.extend(b"DATA");
    be(&mut out, data_len);
    be(&mut out, 0x18);
    out.resize(data_at + 0x20, 0);
    for b in 0..blocks {
        for of in &done {
            let part = &of.data[b * BLOCK_BYTES..((b + 1) * BLOCK_BYTES).min(of.data.len())];
            out.extend(part);
            if b == blocks - 1 {
                out.resize(out.len() + last_padded - part.len(), 0);
            }
        }
    }
    Ok(out)
}

/// A BRSTM's header, checked: every place in it is inside the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Brstm {
    adpcm: bool,
    pub channels: usize,
    pub rate: u32,
    pub samples: usize,
    pub looped: Option<usize>,
    data_at: usize,
    blocks: usize,
    block_bytes: usize,
    block_samples: usize,
    last_samples: usize,
    last_padded: usize,
    coefs: Vec<[i16; 16]>,
}

impl Brstm {
    pub fn parse(b: &[u8]) -> Option<Brstm> {
        let u8_at = |at: usize| b.get(at).map(|v| usize::from(*v));
        let u16_at = |at: usize| Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_be_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
        if !b.starts_with(b"RSTM\xFE\xFF") {
            return None;
        }
        let head = u32_at(0x10)?;
        if b.get(head..head + 4)? != b"HEAD" {
            return None;
        }
        let base = head + 8;
        let info = base + u32_at(base + 4)?;
        let list = base + u32_at(base + 20)?;
        let codec = u8_at(info)?;
        let channels = u8_at(info + 2)?;
        let at = |i: usize| u32_at(info + 8 + i * 4);
        let mut s = Brstm {
            adpcm: codec == 2,
            channels,
            rate: u32::from(u16_at(info + 4)?),
            samples: at(1)?,
            looped: (u8_at(info + 1)? != 0).then_some(at(0)?),
            data_at: at(2)?,
            blocks: at(3)?,
            block_bytes: at(4)?,
            block_samples: at(5)?,
            last_samples: at(7)?,
            last_padded: at(8)?,
            coefs: vec![],
        };
        let whole = s.blocks.checked_sub(1)?.checked_mul(s.block_bytes)?.checked_add(s.last_padded)?.checked_mul(channels)?;
        let good = (codec == 1 || codec == 2)
            && (1..=8).contains(&channels)
            && (8000..=48000).contains(&s.rate)
            && s.samples > 0
            && s.looped.is_none_or(|l| l < s.samples)
            && s.blocks - 1 == (s.samples - 1).checked_div(s.block_samples)?
            && s.samples - (s.blocks - 1) * s.block_samples == s.last_samples
            && s.data_at.checked_add(whole)? <= b.len();
        if !good {
            return None;
        }
        if s.adpcm {
            for c in 0..channels {
                let entry = base + u32_at(list + 8 + c * 8)?;
                let coefs = base + u32_at(entry + 4)?;
                let mut k = [0i16; 16];
                for (i, k) in k.iter_mut().enumerate() {
                    *k = u16_at(coefs + i * 2)? as i16;
                }
                s.coefs.push(k);
            }
        }
        Some(s)
    }

    pub fn adpcm(&self) -> bool {
        self.adpcm
    }

    pub fn seconds(&self) -> f64 {
        self.samples as f64 / f64::from(self.rate)
    }

    /// Its first two channels. (A song of more has its other tracks for other moments.)
    pub fn decode(&self, b: &[u8]) -> Pcm {
        let one = |c: usize| -> Vec<i16> {
            let mut bytes = Vec::with_capacity(self.blocks * self.block_bytes);
            for i in 0..self.blocks {
                let last = i == self.blocks - 1;
                let len = if last { self.last_padded } else { self.block_bytes };
                let at = self.data_at + i * self.block_bytes * self.channels + c * len;
                bytes.extend_from_slice(b.get(at..at + len).unwrap_or_default());
            }
            let mut out = match self.adpcm {
                true => decode_dsp_adpcm(&bytes, self.samples as u64, &self.coefs[c], 0, 0),
                false => decode_pcm16_be(&bytes, self.samples as u64),
            };
            out.resize(self.samples, 0);
            out
        };
        let one = &one;
        let channels = std::thread::scope(|s| {
            let running: Vec<_> = (0..self.channels.min(2)).map(|c| s.spawn(move || one(c))).collect();
            running.into_iter().map(|t| t.join().unwrap_or_default()).collect()
        });
        Pcm { rate: self.rate, channels }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Two channels of tones (`seconds` at 32 kHz).
    pub fn tones(seconds: f64) -> Pcm {
        let n = (seconds * 32000.0) as usize;
        let wave = |f: f64| (0..n).map(move |i| ((i as f64 * f * std::f64::consts::TAU / 32000.0).sin() * 9000.0 + (i as f64 * f * 0.31).sin() * 3000.0) as i16);
        Pcm { rate: 32000, channels: vec![wave(440.0).collect(), wave(660.0).collect()] }
    }

    fn snr(a: &[i16], b: &[i16]) -> f64 {
        let (s, e) = a.iter().zip(b).fold((0f64, 0f64), |(s, e), (x, y)| (s + f64::from(*x).powi(2), e + (f64::from(*x) - f64::from(*y)).powi(2)));
        10.0 * (s / e.max(1.0)).log10()
    }

    #[test]
    fn a_song_reads_back_as_it_was() {
        let song = tones(1.3);
        let file = encode(&song, None).unwrap();
        let read = Brstm::parse(&file).unwrap();
        assert_eq!((read.samples, read.channels, read.rate, read.looped), (song.len(), 2, 32000, None));
        let back = read.decode(&file);
        for (a, b) in song.channels.iter().zip(&back.channels) {
            assert_eq!(a.len(), b.len());
            assert!(snr(a, b) > 25.0, "{} dB", snr(a, b));
        }
    }

    #[test]
    fn a_loop_is_moved_to_a_block_and_keeps_its_seam() {
        let song = tones(2.0);
        let start = 20_000;
        let file = encode(&song, Some(start)).unwrap();
        let read = Brstm::parse(&file).unwrap();
        let moved = read.looped.unwrap();
        assert_eq!(moved, 2 * BLOCK_SAMPLES);
        // As long as it was, and what plays after its end is what plays after its start.
        assert_eq!(read.samples - moved, song.len() - start);
        let back = read.decode(&file);
        let by = moved - start;
        assert!(snr(&song.channels[0][start..moved], &back.channels[0][song.len()..song.len() + by]) > 20.0);
        // A loop shorter than the move.
        let near_end = song.len() - 100;
        let read = Brstm::parse(&encode(&song, Some(near_end)).unwrap()).unwrap();
        assert_eq!(read.samples - read.looped.unwrap(), 100);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let file = encode(&tones(0.6), Some(0)).unwrap();
        assert!(Brstm::parse(&file).is_some());
        assert!(Brstm::parse(&file[..file.len() - 64]).is_none());
        for at in (0..0x130).step_by(3) {
            let mut bad = file.clone();
            bad[at] ^= 0xFF;
            // Refused, or still read without a panic.
            if let Some(s) = Brstm::parse(&bad) {
                assert!(s.decode(&bad).len() == s.samples);
            }
        }
        assert!(Brstm::parse(b"RSTM").is_none());
        assert!(encode(&Pcm::default(), None).is_err());
    }
}
