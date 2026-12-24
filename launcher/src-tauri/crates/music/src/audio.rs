//! A song of any common kind (MP3, WAV, Ogg Vorbis, FLAC, M4A) as the game's own are: 32 kHz, its
//! silence trimmed, its loudness measured (docs/design/music.md §3).

use crate::brstm::Pcm;
use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The rate of the game's own songs (50 of the 51 measured).
pub const RATE: u32 = 32000;
/// The longest song taken: an hour is 132 MB on the card.
const MAX_SECONDS: usize = 60 * 60;
/// The rates sound comes in. (A damaged file can name any, and one of billions was never done being resampled.)
const RATES: std::ops::RangeInclusive<u32> = 4000..=768_000;
/// What P+'s songs come out at, counted with their volume byte (LUFS).
const TARGET: f64 = -16.0;

/// Sound of -1..1, a `Vec` a channel.
#[derive(Debug, Clone, Default)]
pub struct Sound {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
}

#[derive(Debug, Clone, Default)]
pub struct Decoded {
    pub sound: Sound,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// The loop its tags name (LOOPSTART and LOOPLENGTH or LOOPEND), in its own samples.
    pub looped: Option<(usize, usize)>,
}

fn tags(format: &mut dyn FormatReader, out: &mut Decoded) {
    let (mut start, mut length, mut end) = (None, None, None);
    let mut meta = format.metadata();
    let Some(rev) = meta.skip_to_latest() else { return };
    for t in rev.tags() {
        let value = t.value.to_string();
        let key = t.key.rsplit(':').next().unwrap_or_default().to_uppercase();
        let number = value.trim().parse::<usize>().ok();
        match (key.as_str(), t.std_key) {
            ("LOOPSTART" | "LOOP_START", _) => start = number,
            ("LOOPLENGTH" | "LOOP_LENGTH", _) => length = number,
            ("LOOPEND" | "LOOP_END", _) => end = number,
            (_, Some(symphonia::core::meta::StandardTagKey::TrackTitle)) => out.title = Some(value.trim().to_owned()),
            (_, Some(symphonia::core::meta::StandardTagKey::Artist)) => out.artist = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    if let (Some(s), Some(e)) = (start, end.or(start.zip(length).map(|(s, l)| s.saturating_add(l)))) {
        out.looped = (e > s).then_some((s, e));
    }
}

/// Decodes a file. `name`: its ending is a hint of its kind.
pub fn decode(bytes: Vec<u8>, name: &str) -> Result<Decoded, String> {
    let mut hint = Hint::new();
    if let Some((_, ext)) = name.rsplit_once('.') {
        hint.with_extension(&ext.to_lowercase());
    }
    let unknown = |e: Error| format!("This file can't be played ({e}).");
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let mut probed = symphonia::default::get_probe().format(&hint, stream, &options, &MetadataOptions::default()).map_err(unknown)?;
    let mut out = Decoded::default();
    // (An MP3's ID3 tags come before its format.)
    if let Some(mut early) = probed.metadata.get() {
        if let Some(rev) = early.skip_to_latest() {
            for t in rev.tags() {
                match t.std_key {
                    Some(symphonia::core::meta::StandardTagKey::TrackTitle) => out.title = Some(t.value.to_string().trim().to_owned()),
                    Some(symphonia::core::meta::StandardTagKey::Artist) => out.artist = Some(t.value.to_string().trim().to_owned()),
                    _ => {}
                }
            }
        }
    }
    let format = probed.format.as_mut();
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("This file has no sound.")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(unknown)?;
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) if p.track_id() == id => p,
            Ok(_) => continue,
            // The end, or a file cut short: what came until then.
            Err(_) => break,
        };
        let part = match decoder.decode(&packet) {
            Ok(p) => p,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(unknown(e)),
        };
        let (rate, channels) = (part.spec().rate, part.spec().channels.count());
        if part.frames() == 0 || channels == 0 || rate == 0 {
            continue;
        }
        if !RATES.contains(&rate) {
            return Err("This file is damaged.".into());
        }
        if out.sound.channels.is_empty() {
            out.sound = Sound { rate, channels: vec![Vec::new(); channels.min(2)] };
        }
        if rate != out.sound.rate || channels < out.sound.channels.len() {
            continue;
        }
        if buffer.as_ref().is_none_or(|b| b.capacity() < part.capacity() * channels) {
            buffer = Some(SampleBuffer::new(part.capacity() as u64, *part.spec()));
        }
        let samples = buffer.as_mut().expect("made above");
        samples.copy_interleaved_ref(part);
        for (c, to) in out.sound.channels.iter_mut().enumerate() {
            to.extend(samples.samples().iter().skip(c).step_by(channels));
        }
        if out.sound.channels[0].len() / rate as usize > MAX_SECONDS {
            return Err("The file is too large.".into());
        }
    }
    if out.sound.channels.first().is_none_or(Vec::is_empty) {
        return Err("This file has no sound.".into());
    }
    let shortest = out.sound.channels.iter().map(Vec::len).min().unwrap_or(0);
    out.sound.channels.iter_mut().for_each(|c| c.truncate(shortest));
    tags(format, &mut out);
    Ok(out)
}

/// The modified Bessel function I0, for the window below.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// `x` at `rate`: a windowed sinc (Kaiser, about 90 dB down), the tables of its steps made once.
pub fn resample(x: &Sound, rate: u32) -> Sound {
    if x.rate == rate {
        return x.clone();
    }
    const STEPS: usize = 512;
    const ZEROS: f64 = 24.0;
    const BETA: f64 = 9.0;
    let ratio = f64::from(rate) / f64::from(x.rate);
    // Just under the lower of the two rates' halves.
    let cut = ratio.min(1.0) * 0.96;
    let half = (ZEROS / cut).ceil() as usize;
    let width = 2 * half;
    let tables: Vec<f32> = (0..=STEPS)
        .flat_map(|s| {
            let frac = s as f64 / STEPS as f64;
            let row: Vec<f64> = (0..width)
                .map(|i| {
                    let t = i as f64 - (half as f64 - 1.0) - frac;
                    let w = 1.0 - (t / half as f64).powi(2);
                    let a = t * cut * std::f64::consts::PI;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    if w <= 0.0 { 0.0 } else { cut * sinc * bessel(BETA * w.sqrt()) / bessel(BETA) }
                })
                .collect();
            let sum: f64 = row.iter().sum();
            row.into_iter().map(move |v| (v / sum) as f32)
        })
        .collect();
    let n = (x.channels[0].len() as f64 * ratio).floor() as usize;
    let one = |c: &Vec<f32>| -> Vec<f32> {
        (0..n)
            .map(|o| {
                let at = o as f64 / ratio;
                let first = at.floor() as isize - (half as isize - 1);
                let step = at.fract() * STEPS as f64;
                let (row, mix) = (step as usize, step.fract() as f32);
                let (a, b) = (&tables[row * width..][..width], &tables[(row + 1).min(STEPS) * width..][..width]);
                let sample = |k: usize| usize::try_from(first + k as isize).ok().and_then(|i| c.get(i)).copied().unwrap_or(0.0);
                (0..width).map(|k| sample(k) * (a[k] + (b[k] - a[k]) * mix)).sum()
            })
            .collect()
    };
    let one = &one;
    let channels = std::thread::scope(|s| {
        let running: Vec<_> = x.channels.iter().map(|c| s.spawn(move || one(c))).collect();
        running.into_iter().map(|t| t.join().unwrap_or_default()).collect()
    });
    Sound { rate, channels }
}

/// Where the sound starts and ends without the silence around it (-60 dB).
pub fn trimmed(x: &Sound) -> (usize, usize) {
    let loud = |i: usize| x.channels.iter().any(|c| c[i].abs() > 0.001);
    let n = x.channels.first().map_or(0, Vec::len);
    match (0..n).find(|&i| loud(i)) {
        Some(first) => (first, (first..n).rev().find(|&i| loud(i)).map_or(n, |i| i + 1)),
        None => (0, n),
    }
}

/// Integrated loudness (ITU-R BS.1770-4), in LUFS; None for silence.
pub fn loudness(x: &Sound) -> Option<f64> {
    use std::f64::consts::PI;
    let fs = f64::from(x.rate);
    // The two filters of BS.1770, for any rate.
    let shelf = {
        let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (PI * f0 / fs).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        ([(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    let high = {
        let (f0, q) = (38.13547087602444, 0.5003270373238773);
        let k = (PI * f0 / fs).tan();
        let a0 = 1.0 + k / q + k * k;
        ([1.0, -2.0, 1.0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    let filter = |x: Vec<f64>, (b, a): ([f64; 3], [f64; 2])| -> Vec<f64> {
        let (mut z1, mut z2) = (0.0, 0.0);
        x.into_iter()
            .map(|v| {
                let y = b[0] * v + z1;
                z1 = b[1] * v - a[0] * y + z2;
                z2 = b[2] * v - a[1] * y;
                y
            })
            .collect()
    };
    // The energy of 100 ms steps; a window is four of them.
    let step = (fs / 10.0) as usize;
    let mut steps: Vec<f64> = Vec::new();
    for c in &x.channels {
        let y = filter(filter(c.iter().map(|v| f64::from(*v)).collect(), shelf), high);
        for (i, part) in y.chunks_exact(step).enumerate() {
            let e = part.iter().map(|v| v * v).sum::<f64>() / step as f64;
            match steps.get_mut(i) {
                Some(s) => *s += e,
                None => steps.push(e),
            }
        }
    }
    // (One channel plays from both sides.)
    if x.channels.len() == 1 {
        steps.iter_mut().for_each(|s| *s *= 2.0);
    }
    let windows: Vec<f64> = if steps.len() < 4 { steps } else { steps.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect() };
    let lufs = |e: f64| -0.691 + 10.0 * e.log10();
    let mean = |over: f64| {
        let kept: Vec<f64> = windows.iter().copied().filter(|e| lufs(*e) > over).collect();
        (!kept.is_empty()).then(|| kept.iter().sum::<f64>() / kept.len() as f64)
    };
    let first = mean(-70.0)?;
    mean(lufs(first) - 10.0).map(lufs)
}

/// How loud to make a song of `lufs`, whose highest sample is `peak`: the gain its samples get, and the volume byte
/// of its list entry. The byte only lowers, so a quiet song is raised first, as far as it goes.
pub fn volume_for(lufs: Option<f64>, peak: f32) -> (f32, u8) {
    let Some(lufs) = lufs else { return (1.0, 90) };
    let need = 10f64.powf((TARGET - lufs) / 20.0);
    if need <= 1.0 {
        return (1.0, (127.0 * need).round().clamp(1.0, 127.0) as u8);
    }
    (need.min(0.99 / f64::from(peak.max(1e-6))).max(1.0) as f32, 127)
}

pub fn peak(x: &Sound) -> f32 {
    x.channels.iter().flatten().fold(0.0, |m, v| m.max(v.abs()))
}

pub fn to_pcm(x: &Sound, gain: f32) -> Pcm {
    let one = |c: &Vec<f32>| c.iter().map(|v| (v * gain * 32767.0).round().clamp(-32768.0, 32767.0) as i16).collect();
    Pcm { rate: x.rate, channels: x.channels.iter().map(one).collect() }
}

pub fn from_pcm(x: &Pcm) -> Sound {
    Sound { rate: x.rate, channels: x.channels.iter().map(|c| c.iter().map(|v| f32::from(*v) / 32768.0).collect()).collect() }
}

/// How loud each of `n` even parts of the song is, 0-255, the loudest 255. (Not its peaks: those of a loud song are
/// all the same.)
pub fn outline(x: &Sound, n: usize) -> Vec<u8> {
    let len = x.channels.first().map_or(0, Vec::len);
    if len == 0 {
        return Vec::new();
    }
    let loud: Vec<f64> = (0..n)
        .map(|i| {
            let part = i * len / n..((i + 1) * len / n).max(i * len / n + 1).min(len);
            let sum: f64 = x.channels.iter().flat_map(|c| c.get(part.clone()).unwrap_or_default()).map(|v| f64::from(v * v)).sum();
            (sum / (part.len().max(1) * x.channels.len()) as f64).sqrt()
        })
        .collect();
    let most = loud.iter().fold(1e-6, |m: f64, v| m.max(*v));
    loud.iter().map(|v| (v / most * 255.0) as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, seconds: f64, level: f32) -> Sound {
        let one: Vec<f32> = (0..(f64::from(rate) * seconds) as usize)
            .map(|i| (i as f64 * hz * std::f64::consts::TAU / f64::from(rate)).sin() as f32 * level)
            .collect();
        Sound { rate, channels: vec![one.clone(), one] }
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_level_at_another_rate() {
        for from in [44100, 48000, 22050] {
            let got = resample(&tone(from, 1000.0, 0.5, 0.5), RATE);
            let want = tone(RATE, 1000.0, 0.5, 0.5);
            assert!(got.channels[0].len().abs_diff(want.channels[0].len()) <= 1);
            // (The ends have nothing beyond them.)
            for i in 200..got.channels[0].len() - 200 {
                assert!((got.channels[0][i] - want.channels[0][i]).abs() < 0.001, "{from} at {i}");
            }
        }
        // What the lower rate can't hold is gone, not folded back (but for the clicks of the tone's cut ends).
        let got = resample(&tone(48000, 20000.0, 0.2, 0.5), RATE);
        assert!(got.channels[0][200..got.channels[0].len() - 200].iter().all(|v| v.abs() < 0.001));
    }

    #[test]
    fn loudness_is_the_standards() {
        // BS.1770: a 997 Hz tone at 0 dBFS in one channel is -3.01 LUFS, so in both -20 dBFS is -20.
        let l = loudness(&tone(48000, 997.0, 3.0, 0.1)).unwrap();
        assert!((l + 20.0).abs() < 0.1, "{l}");
        let l = loudness(&tone(32000, 997.0, 3.0, 0.1)).unwrap();
        assert!((l + 20.0).abs() < 0.1, "{l}");
        assert_eq!(loudness(&tone(32000, 997.0, 3.0, 0.0)), None);
    }

    #[test]
    fn a_loud_song_gets_a_lower_byte_and_a_quiet_one_more_gain() {
        assert_eq!(volume_for(Some(-16.0), 0.9), (1.0, 127));
        assert_eq!(volume_for(Some(-11.2), 1.0), (1.0, 73));
        let (gain, byte) = volume_for(Some(-22.0), 0.3);
        assert!((gain - 1.995).abs() < 0.01 && byte == 127);
        // Never past what a sample holds.
        assert!((volume_for(Some(-40.0), 0.5).0 - 1.98).abs() < 0.001);
    }

    #[test]
    fn silence_around_a_song_is_found() {
        let mut x = tone(RATE, 500.0, 0.1, 0.5);
        for c in &mut x.channels {
            c.splice(0..0, vec![0.0; 100]);
            c.extend(vec![0.0; 50]);
        }
        let (a, b) = trimmed(&x);
        assert!((100..103).contains(&a) && b <= 3300 && b > 3290, "{a} {b}");
    }

    #[test]
    fn a_wav_decodes_and_another_file_does_not() {
        let pcm = crate::brstm::tests::tones(0.3);
        let wav = ppo_brawl_assets::wav::encode_wav(32000.0, &pcm.channels).unwrap();
        let got = decode(wav, "a.wav").unwrap();
        assert_eq!(to_pcm(&got.sound, 32768.0 / 32767.0), pcm);
        assert!(decode(vec![7; 5000], "a.mp3").is_err());
        assert!(decode(b"TLST".to_vec(), "a.txt").is_err());
        // (Its rate is at 24.)
        for rate in [0xFF00_AC44u32, 1] {
            let mut wav = ppo_brawl_assets::wav::encode_wav(32000.0, &pcm.channels).unwrap();
            wav[24..28].copy_from_slice(&rate.to_le_bytes());
            assert!(decode(wav, "a.wav").is_err());
        }
    }
}
