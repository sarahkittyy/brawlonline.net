//! NW4R wave sound data (RWSD, magic "RWSD"), the file a BRSAR's wave sounds point into.
//!
//!   header (0x20): common NW4R header, DATA offset/length, WAVE offset/length
//!   DATA: a reference list of sound entries; each has a WSD info block (pitch, pan, ...), a track table (note
//!         events) and a note table (wave index, key, volume, pitch)
//!   WAVE: offsets to wave infos (encoding, channels, sample rate, loop, sample count, data location, per-channel
//!         data offset and DSP-ADPCM coefficients)
//! The samples themselves are not in the RWSD header: they are in the file's wave data area of its BRSAR group, at
//! `dataLocation + channel.dataOffset` (format versions up to 1.2, which is what Brawl uses; 1.3 moved them into an
//! RWAR and is not supported here).
//!
//! Layout ported from BrawlLib (BrawlCrate, GPL-3.0): BrawlLib/SSBB/Types/Audio/RWSD.cs, RWAV.cs (WaveInfo,
//! ChannelInfo, ADPCMInfo), BrawlLib/SSBB/ResourceNodes/RSAR/File Types/RWSD/*. https://github.com/soopercool101/BrawlCrate
//
// SPDX-License-Identifier: GPL-3.0-or-later

use super::dsp_adpcm::{decode_dsp_adpcm, decode_pcm16_be, decode_pcm8, nibbles_to_samples, samples_to_nibbles};
use crate::js::{
    align, byte, copy_into, latin1_slice, math_round, put_f32be, put_i16be, put_i32be, put_u16be, put_u32be,
    read_f32be, read_i16be, read_i32be, read_u16be, read_u32be, write_latin1, Error, Result,
};

/// `WaveEncoding`'s members.
pub mod wave_encoding {
    pub const PCM8: u32 = 0;
    pub const PCM16: u32 = 1;
    pub const ADPCM: u32 = 2;
}

/// `WAVE_ENCODING_NAMES[encoding]`.
pub fn wave_encoding_name(encoding: u32) -> Option<&'static str> {
    match encoding {
        0 => Some("PCM8"),
        1 => Some("PCM16"),
        2 => Some("ADPCM"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RwsdNoteEvent {
    pub position: f32,
    pub length: f32,
    pub note_index: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RwsdNote {
    /// Where its info is in the file.
    pub at: usize,
    pub wave_index: i32,
    pub original_key: u8,
    pub volume: u8,
    pub pan: u8,
    pub pitch: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RwsdEntry {
    /// Where its WSD info is in the file.
    pub at: usize,
    pub pitch: f32,
    /// `None` where the file ends right after the pitch (`undefined`).
    pub pan: Option<u8>,
    pub tracks: Vec<Vec<RwsdNoteEvent>>,
    pub notes: Vec<RwsdNote>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RwsdChannel {
    /// Offset of the channel's samples from the wave's data location.
    pub data_offset: u32,
    pub coefs: Option<Vec<i16>>,
    pub hist1: i16,
    pub hist2: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RwsdWave {
    pub encoding: u32,
    pub looped: bool,
    pub sample_rate: u32,
    /// In samples.
    pub loop_start: u64,
    /// In samples (the loop end for looped waves).
    pub sample_count: u64,
    /// Offset of the wave's samples in the file's wave data.
    pub data_location: u32,
    pub channels: Vec<RwsdChannel>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rwsd {
    pub version: u32,
    pub entries: Vec<RwsdEntry>,
    pub waves: Vec<RwsdWave>,
}

pub fn is_rwsd(buf: &[u8]) -> bool {
    buf.len() >= 0x20 && buf[0] == 0x52 && buf[1] == 0x57 && buf[2] == 0x53 && buf[3] == 0x44
}

fn check(cond: bool, msg: impl FnOnce() -> String) -> Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Error::new(format!("RWSD: {}", msg())))
    }
}

pub fn parse_rwsd(buf: &[u8]) -> Result<Rwsd> {
    check(is_rwsd(buf), || "not an RWSD file".into())?;
    check(read_u16be(buf, 4)? == 0xfeff, || "not big-endian".into())?;
    let version = read_u16be(buf, 6)? as u32;
    check((version & 0xff) < 3, || format!("version {version:x} (RWAR-based) is not supported"))?;
    let data_offset = read_u32be(buf, 0x10)? as i64;
    let wave_offset = read_u32be(buf, 0x18)? as i64;
    check(latin1_slice(buf, data_offset, data_offset + 4) == "DATA", || "missing DATA block".into())?;

    // DATA: references are 8-byte "ruint"s relative to the DATA block + 8.
    let base = data_offset + 8;
    let ref_at = |off: i64| -> Result<i64> { Ok(base + read_u32be(buf, off + 4)? as i64) };
    let list = |addr: i64| -> Result<Vec<i64>> {
        let n = read_u32be(buf, addr)? as i64;
        check(addr + 4 + n * 8 <= buf.len() as i64, || "DATA list out of range".into())?;
        (0..n).map(|i| ref_at(addr + 4 + i * 8)).collect()
    };
    let mut entries = Vec::new();
    for e in list(base)? {
        let wsd = ref_at(e)?;
        // Track table -> track (a reference to its note event list) -> note events.
        let mut tracks = Vec::new();
        for t in list(ref_at(e + 8)?)? {
            let mut events = Vec::new();
            for ev in list(ref_at(t)?)? {
                events.push(RwsdNoteEvent {
                    position: read_f32be(buf, ev)?,
                    length: read_f32be(buf, ev + 4)?,
                    note_index: read_u32be(buf, ev + 8)?,
                });
            }
            tracks.push(events);
        }
        let mut notes = Vec::new();
        for n in list(ref_at(e + 16)?)? {
            let wave_index = read_i32be(buf, n)?;
            let pitch = read_f32be(buf, n + 0x10)?;
            notes.push(RwsdNote {
                at: n as usize,
                wave_index,
                original_key: buf[n as usize + 0x0c],
                volume: buf[n as usize + 0x0d],
                pan: buf[n as usize + 0x0e],
                pitch,
            });
        }
        entries.push(RwsdEntry { at: wsd as usize, pitch: read_f32be(buf, wsd)?, pan: byte(buf, wsd + 4), tracks, notes });
    }

    // WAVE: u32 count, then offsets relative to the WAVE block.
    let mut waves = Vec::new();
    if wave_offset > 0 && latin1_slice(buf, wave_offset, wave_offset + 4) == "WAVE" {
        let count = read_u32be(buf, wave_offset + 8)? as i64;
        for i in 0..count {
            waves.push(parse_wave_info(buf, wave_offset + read_u32be(buf, wave_offset + 12 + i * 4)? as i64)?);
        }
    }
    Ok(Rwsd { version, entries, waves })
}

fn parse_wave_info(buf: &[u8], w: i64) -> Result<RwsdWave> {
    check(w + 0x1c <= buf.len() as i64, || "wave info out of range".into())?;
    let wu = w as usize;
    let encoding = buf[wu] as u32;
    let channel_count = buf[wu + 2] as i64;
    let sample_rate = ((buf[wu + 3] as u32) << 16) | read_u16be(buf, w + 4)? as u32;
    let to_samples = |v: u32| if encoding == wave_encoding::ADPCM { nibbles_to_samples(v as u64) } else { v as u64 };
    let table = w + read_u32be(buf, w + 0x10)? as i64;
    let mut channels = Vec::new();
    for c in 0..channel_count {
        let ci = w + read_u32be(buf, table + c * 4)? as i64;
        let adpcm_off = read_u32be(buf, ci + 4)? as i64;
        let mut coefs = None;
        let mut hist1 = 0;
        let mut hist2 = 0;
        if encoding == wave_encoding::ADPCM && adpcm_off != 0 {
            let a = w + adpcm_off;
            let mut list = Vec::with_capacity(16);
            for k in 0..16 {
                list.push(read_i16be(buf, a + k * 2)?);
            }
            coefs = Some(list);
            hist1 = read_i16be(buf, a + 0x24)?;
            hist2 = read_i16be(buf, a + 0x26)?;
        }
        channels.push(RwsdChannel { data_offset: read_u32be(buf, ci)?, coefs, hist1, hist2 });
    }
    Ok(RwsdWave {
        encoding,
        looped: buf[wu + 1] != 0,
        sample_rate,
        loop_start: to_samples(read_u32be(buf, w + 8)?),
        sample_count: to_samples(read_u32be(buf, w + 0x0c)?),
        data_location: read_u32be(buf, w + 0x14)?,
        channels,
    })
}

/// Decodes one wave of an RWSD to 16-bit PCM, one array per channel.
pub fn decode_rwsd_wave(wave: &RwsdWave, wave_data: &[u8]) -> Result<Vec<Vec<i16>>> {
    let mut out = Vec::new();
    for ch in &wave.channels {
        let start = wave.data_location as usize + ch.data_offset as usize;
        if start > wave_data.len() {
            return Err(Error::new(format!(
                "RWSD: wave data at {start} is out of range ({} bytes)",
                wave_data.len()
            )));
        }
        let data = &wave_data[start..];
        out.push(match wave.encoding {
            wave_encoding::ADPCM => {
                let Some(coefs) = &ch.coefs else {
                    return Err(Error::new("RWSD: ADPCM wave without coefficients"));
                };
                decode_dsp_adpcm(data, wave.sample_count, coefs, ch.hist1, ch.hist2)
            }
            wave_encoding::PCM16 => decode_pcm16_be(data, wave.sample_count),
            wave_encoding::PCM8 => decode_pcm8(data, wave.sample_count),
            other => return Err(Error::new(format!("RWSD: unknown wave encoding {other}"))),
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSound {
    /// Playback rate: the wave's sample rate times the entry's and note's pitch. A JavaScript number: a whole
    /// one, or Infinity for a pitch that is.
    pub sample_rate: f64,
    pub channels: Vec<Vec<i16>>,
    pub wave_index: i32,
    pub wave: RwsdWave,
    /// Note events in the entry (1 for nearly every sound effect; only the first is rendered).
    pub note_events: usize,
}

/// Decodes the wave a sound entry plays (its first note event, as the game plays a one-note wave sound).
pub fn decode_rwsd_sound(rwsd: &Rwsd, wave_data: &[u8], entry_index: i64) -> Result<DecodedSound> {
    let entry = usize::try_from(entry_index).ok().and_then(|i| rwsd.entries.get(i));
    let Some(entry) = entry else {
        return Err(Error::new(format!("RWSD: no entry {entry_index} ({} entries)", rwsd.entries.len())));
    };
    let events: Vec<&RwsdNoteEvent> = entry.tracks.iter().flatten().collect();
    let note_index = events.first().map(|e| e.note_index as usize).unwrap_or(0);
    let Some(note) = entry.notes.get(note_index) else {
        return Err(Error::new(format!("RWSD: entry {entry_index} has no note")));
    };
    let wave = usize::try_from(note.wave_index).ok().and_then(|i| rwsd.waves.get(i));
    let Some(wave) = wave else {
        return Err(Error::new(format!("RWSD: entry {entry_index} plays missing wave {}", note.wave_index)));
    };
    // `x || 1`: 1 for a pitch of 0 or NaN.
    let or_one = |p: f32| if p == 0.0 || p.is_nan() { 1.0 } else { p as f64 };
    let pitch = or_one(entry.pitch) * or_one(note.pitch);
    Ok(DecodedSound {
        sample_rate: f64::max(1.0, math_round(wave.sample_rate as f64 * pitch)),
        channels: decode_rwsd_wave(wave, wave_data)?,
        wave_index: note.wave_index,
        wave: wave.clone(),
        note_events: events.len(),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Builder, for synthetic test fixtures.

#[derive(Debug, Clone, Default)]
pub struct BuildRwsdChannel {
    /// The encoded sample bytes.
    pub data: Vec<u8>,
    /// The ADPCM coefficients for ADPCM waves.
    pub coefs: Option<Vec<i16>>,
    pub hist1: Option<i16>,
    pub hist2: Option<i16>,
}

#[derive(Debug, Clone, Default)]
pub struct BuildRwsdWave {
    pub encoding: u32,
    pub sample_rate: u32,
    pub sample_count: u64,
    pub channels: Vec<BuildRwsdChannel>,
    pub looped: Option<bool>,
    pub loop_start: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct BuildRwsdEntry {
    pub wave_index: i32,
    pub pitch: Option<f32>,
    pub note_pitch: Option<f32>,
}

/// An RWSD header and the matching wave data area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltRwsd {
    pub header: Vec<u8>,
    pub wave_data: Vec<u8>,
}

/// Builds an RWSD header (version 1.2) and the matching wave data area.
pub fn build_rwsd(entries: &[BuildRwsdEntry], waves: &[BuildRwsdWave]) -> BuiltRwsd {
    // DATA block: list, then per entry: DATAEntry (0x18), WSD info (0x20), track table (list of 1), track (a reference),
    // event list (list of 1), note event (0x10), note table (list of 1), note info (0x30).
    let per_entry = 0x18 + 0x20 + 12 + 8 + 12 + 0x10 + 12 + 0x30;
    let list_len = 4 + entries.len() * 8;
    let data_body_len = align(list_len + entries.len() * per_entry, 4);
    let mut data = vec![0u8; 8 + data_body_len];
    write_latin1(&mut data, "DATA", 0);
    let len = data.len() as u32;
    put_u32be(&mut data, len, 4);
    let b = 8usize; // offsets below are relative to here
    fn set_ref(data: &mut [u8], b: usize, at: usize, off: usize) {
        data[b + at] = 1;
        put_u32be(data, off as u32, b + at + 4);
    }
    put_u32be(&mut data, entries.len() as u32, b);
    for (i, e) in entries.iter().enumerate() {
        let p = list_len + i * per_entry;
        set_ref(&mut data, b, 4 + i * 8, p);
        let wsd = p + 0x18;
        let track_table = wsd + 0x20;
        let track = track_table + 12;
        let event_list = track + 8;
        let event = event_list + 12;
        let note_table = event + 0x10;
        let note = note_table + 12;
        set_ref(&mut data, b, p, wsd);
        set_ref(&mut data, b, p + 8, track_table);
        set_ref(&mut data, b, p + 16, note_table);
        put_f32be(&mut data, e.pitch.unwrap_or(1.0), b + wsd);
        data[b + wsd + 4] = 64;
        put_u32be(&mut data, 1, b + track_table);
        set_ref(&mut data, b, track_table + 4, track);
        set_ref(&mut data, b, track, event_list);
        put_u32be(&mut data, 1, b + event_list);
        set_ref(&mut data, b, event_list + 4, event);
        put_f32be(&mut data, 0.0, b + event);
        put_f32be(&mut data, 1.0, b + event + 4);
        put_u32be(&mut data, 0, b + event + 8);
        put_u32be(&mut data, 1, b + note_table);
        set_ref(&mut data, b, note_table + 4, note);
        put_i32be(&mut data, e.wave_index, b + note);
        data[b + note + 0x0c] = 60;
        data[b + note + 0x0d] = 127;
        data[b + note + 0x0e] = 64;
        put_f32be(&mut data, e.note_pitch.unwrap_or(1.0), b + note + 0x10);
    }

    // WAVE block and wave data.
    let mut infos: Vec<Vec<u8>> = Vec::new();
    let mut wave_data: Vec<u8> = Vec::new();
    let mut data_pos = 0usize;
    for w in waves {
        let n = w.channels.len();
        let adpcm = w.encoding == wave_encoding::ADPCM;
        let table_off = 0x1c;
        let chan_off = table_off + n * 4;
        let adpcm_off = chan_off + n * 0x1c;
        let mut info = vec![0u8; adpcm_off + if adpcm { n * 0x30 } else { 0 }];
        info[0] = w.encoding as u8;
        info[1] = w.looped.unwrap_or(false) as u8;
        info[2] = n as u8;
        info[3] = (w.sample_rate >> 16) as u8;
        put_u16be(&mut info, w.sample_rate as u16, 4);
        let units = |s: u64| if adpcm { samples_to_nibbles(s) } else { s };
        put_u32be(&mut info, units(w.loop_start.unwrap_or(0)) as u32, 8);
        put_u32be(&mut info, units(w.sample_count) as u32, 0x0c);
        put_u32be(&mut info, table_off as u32, 0x10);
        put_u32be(&mut info, data_pos as u32, 0x14);
        let mut ch_data = 0usize;
        for (c, ch) in w.channels.iter().enumerate() {
            put_u32be(&mut info, (chan_off + c * 0x1c) as u32, table_off + c * 4);
            let ci = chan_off + c * 0x1c;
            put_u32be(&mut info, ch_data as u32, ci);
            if adpcm {
                let a = adpcm_off + c * 0x30;
                put_u32be(&mut info, a as u32, ci + 4);
                for (k, v) in ch.coefs.iter().flatten().enumerate() {
                    put_i16be(&mut info, *v, a + k * 2);
                }
                put_i16be(&mut info, ch.hist1.unwrap_or(0), a + 0x24);
                put_i16be(&mut info, ch.hist2.unwrap_or(0), a + 0x26);
            }
            let padded = align(ch.data.len(), 0x20);
            wave_data.extend_from_slice(&ch.data);
            wave_data.resize(wave_data.len() + padded - ch.data.len(), 0);
            ch_data += padded;
        }
        data_pos += ch_data;
        infos.push(info);
    }
    let wave_head_len = align(12 + waves.len() * 4, 4);
    let mut wave = vec![0u8; wave_head_len + infos.iter().map(|i| align(i.len(), 4)).sum::<usize>()];
    write_latin1(&mut wave, "WAVE", 0);
    let len = wave.len() as u32;
    put_u32be(&mut wave, len, 4);
    put_u32be(&mut wave, waves.len() as u32, 8);
    let mut q = wave_head_len;
    for (i, info) in infos.iter().enumerate() {
        put_u32be(&mut wave, q as u32, 12 + i * 4);
        copy_into(&mut wave, info, q);
        q += align(info.len(), 4);
    }

    let mut header = vec![0u8; 0x20];
    write_latin1(&mut header, "RWSD", 0);
    put_u16be(&mut header, 0xfeff, 4);
    put_u16be(&mut header, 0x0102, 6);
    put_u32be(&mut header, (0x20 + data.len() + wave.len()) as u32, 8);
    put_u16be(&mut header, 0x20, 0x0c);
    put_u16be(&mut header, 2, 0x0e);
    put_u32be(&mut header, 0x20, 0x10);
    put_u32be(&mut header, data.len() as u32, 0x14);
    put_u32be(&mut header, (0x20 + data.len()) as u32, 0x18);
    put_u32be(&mut header, wave.len() as u32, 0x1c);
    header.extend_from_slice(&data);
    header.extend_from_slice(&wave);
    BuiltRwsd { header, wave_data }
}
