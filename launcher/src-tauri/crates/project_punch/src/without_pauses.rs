//! A replay without the frames its pauses stood still, for the Training Mode pack's card.
//!
//! The pack counts a replay's frames by the game's own frame counter, which stands still in a pause
//! while the file's frames go on: a replay with a pause in it stopped there. So the copy on the card
//! has those frames taken out, and START with them. What is left is the same game, frame by frame,
//! with the checksums it was recorded with. The player's own file is only read.
//!
//! Which frames: the ones whose checksum is the one before's (it covers the frame counter, so no
//! frame that was played has it). A Wii's file has a checksum every eighth frame only and lists the
//! pauses of an offline game in its ENDG instead (`pauses`: [first frame, frames] each).

use std::io::{Read, Write};

const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];
const HEADER_SIZE: usize = 32;
const CHUNK_HEADER: usize = 20;
const TRAILER_SIZE: usize = 16;
const FLAG_DEFLATE: u32 = 1;
const FLAG_CRITICAL: u32 = 2;
/// ReplayFile.h's MAX_FRAME_CHUNK, the largest raw chunk read here.
const MAX_RAW: usize = 1 << 20;
/// ReplayFile.h's MAX_FRAMES.
const MAX_FRAMES: usize = 60 * 60 * 60;
const FRAMES_PER_CHUNK: usize = 60;
const PAD_SIZE: usize = 0x40;
/// gfPadStatus: its six button words, START in the third byte of each.
const PAD_WORDS: usize = 0x18;
const PAD_START: u8 = 0x10;

/// A replay's pauses: the first frame that stood still and how many did, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pauses(pub Vec<(u32, u32)>);

impl Pauses {
    /// Where the replay's frame `frame` is without them (in a pause: the last frame before it).
    pub fn frame_without(&self, frame: u32) -> u32 {
        let gone: u32 = self.0.iter().map(|&(at, n)| if frame < at { 0 } else { n.min(frame - at + 1) }).sum();
        frame - gone
    }

    fn holds(&self, frame: u32) -> bool {
        self.0.iter().any(|&(at, n)| frame >= at && frame - at < n)
    }
}

struct Chunk<'a> {
    kind: [u8; 4],
    flags: u32,
    stored: &'a [u8],
    /// The whole chunk as it is in the file.
    bytes: &'a [u8],
}

fn u32_le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Chunk<'_> {
    fn raw(&self, raw_len: usize) -> Option<Vec<u8>> {
        if raw_len > MAX_RAW {
            return None;
        }
        let mut raw = Vec::new();
        if self.flags & FLAG_DEFLATE == 0 {
            raw.extend_from_slice(self.stored);
        } else {
            flate2::read::ZlibDecoder::new(self.stored).take(raw_len as u64 + 1).read_to_end(&mut raw).ok()?;
        }
        (raw.len() == raw_len).then_some(raw)
    }

    fn whole(&self) -> Option<Vec<u8>> {
        self.raw(u32_le(self.bytes, 12)? as usize)
    }
}

/// The chunks of a whole file, up to its trailer. None: it was cut off or is damaged.
fn chunks(data: &[u8]) -> Option<(usize, Vec<Chunk<'_>>)> {
    if data.len() < HEADER_SIZE || data[..8] != MAGIC {
        return None;
    }
    let header = u32_le(data, 12)? as usize;
    if !(HEADER_SIZE..=4096).contains(&header) {
        return None;
    }
    let (mut at, mut out) = (header, Vec::new());
    loop {
        if data.get(at..at + 4)? == b"BRPT" {
            return (data.len() >= at + TRAILER_SIZE).then_some((header, out));
        }
        let stored_len = u32_le(data, at + 8)? as usize;
        let end = (at + CHUNK_HEADER).checked_add(stored_len)?;
        let bytes = data.get(at..end)?;
        let stored = &bytes[CHUNK_HEADER..];
        if crc32fast::hash(stored) != u32_le(bytes, 16)? {
            return None;
        }
        out.push(Chunk { kind: bytes[..4].try_into().ok()?, flags: u32_le(bytes, 4)?, stored, bytes });
        at = end;
    }
}

fn chunk(kind: &[u8; 4], flags: u32, raw: &[u8]) -> Option<Vec<u8>> {
    let stored = if flags & FLAG_DEFLATE == 0 {
        raw.to_vec()
    } else {
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(raw).ok()?;
        enc.finish().ok()?
    };
    let mut out = kind.to_vec();
    for v in [flags, stored.len() as u32, raw.len() as u32, crc32fast::hash(&stored)] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&stored);
    Some(out)
}

/// FRMS: u32 first, u16 count, u8 ports, u8 0, each port's pads (each XORed with the one before in
/// the chunk), u32 checksums, u16 parts and the parts.
#[derive(Default)]
struct Frames {
    first: u32,
    ports: u8,
    /// Each frame's pads, one after the other for the ports there are.
    pads: Vec<Vec<u8>>,
    sums: Vec<u32>,
}

impl Frames {
    fn add(&mut self, raw: &[u8]) -> Option<()> {
        let first = u32_le(raw, 0)?;
        let count = u16::from_le_bytes(raw.get(4..6)?.try_into().ok()?) as usize;
        let ports = *raw.get(6)?;
        if self.pads.is_empty() {
            (self.first, self.ports) = (first, ports);
        }
        if ports != self.ports || ports > 15 || first as usize != self.first as usize + self.pads.len() || self.pads.len() + count > MAX_FRAMES {
            return None;
        }
        let players = ports.count_ones() as usize;
        let at = self.pads.len();
        self.pads.resize(at + count, vec![0u8; players * PAD_SIZE]);
        for p in 0..players {
            let mut pad = [0u8; PAD_SIZE];
            for f in 0..count {
                let from = 8 + (p * count + f) * PAD_SIZE;
                for (to, x) in pad.iter_mut().zip(raw.get(from..from + PAD_SIZE)?) {
                    *to ^= x;
                }
                self.pads[at + f][p * PAD_SIZE..(p + 1) * PAD_SIZE].copy_from_slice(&pad);
            }
        }
        for f in 0..count {
            self.sums.push(u32_le(raw, 8 + players * count * PAD_SIZE + 4 * f)?);
        }
        Some(())
    }

    fn stood_still(&self) -> Pauses {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for i in 1..self.sums.len() {
            if self.sums[i] == 0 || self.sums[i] != self.sums[i - 1] {
                continue;
            }
            let frame = self.first + i as u32;
            match out.last_mut() {
                Some((at, n)) if *at + *n == frame => *n += 1,
                _ => out.push((frame, 1)),
            }
        }
        Pauses(out)
    }

    /// The chunks of the frames `keep`, without START.
    fn written(&self, keep: &[usize]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        for (c, part) in keep.chunks(FRAMES_PER_CHUNK).enumerate() {
            let mut raw = (self.first + (c * FRAMES_PER_CHUNK) as u32).to_le_bytes().to_vec();
            raw.extend_from_slice(&(part.len() as u16).to_le_bytes());
            raw.extend_from_slice(&[self.ports, 0]);
            for p in 0..self.ports.count_ones() as usize {
                let mut before = [0u8; PAD_SIZE];
                for &f in part {
                    let mut pad: [u8; PAD_SIZE] = self.pads[f][p * PAD_SIZE..(p + 1) * PAD_SIZE].try_into().ok()?;
                    for word in (0..PAD_WORDS).step_by(4) {
                        pad[word + 2] &= !PAD_START;
                    }
                    raw.extend(pad.iter().zip(before).map(|(a, b)| a ^ b));
                    before = pad;
                }
            }
            for &f in part {
                raw.extend_from_slice(&self.sums[f].to_le_bytes());
            }
            raw.extend_from_slice(&[0, 0]);
            out.extend(chunk(b"FRMS", FLAG_DEFLATE | FLAG_CRITICAL, &raw)?);
        }
        Some(out)
    }
}

fn listed(end: &serde_json::Value) -> Option<Pauses> {
    let list = end.get("pauses")?.as_array()?;
    let mut out = Vec::new();
    let mut after = 0u32;
    for v in list {
        let at = u32::try_from(v.get(0)?.as_u64()?).ok()?;
        let n = u32::try_from(v.get(1)?.as_u64()?).ok()?;
        if at < after || n == 0 {
            return None;
        }
        after = at.checked_add(n)?;
        out.push((at, n));
    }
    Some(Pauses(out))
}

/// The replay `data` without its pauses, and where they were. None: it has none, or is no whole
/// replay this can read (it goes onto the card as it is).
pub fn without_pauses(data: &[u8]) -> Option<(Vec<u8>, Pauses)> {
    let (header, all) = chunks(data)?;
    let mut frames = Frames::default();
    for c in all.iter().filter(|c| &c.kind == b"FRMS") {
        frames.add(&c.whole()?)?;
    }
    let last = all.iter().rev().find(|c| &c.kind == b"ENDG")?;
    let mut end: serde_json::Value = serde_json::from_slice(&last.whole()?).ok()?;
    let pauses = listed(&end).unwrap_or_else(|| frames.stood_still());
    let frame_at = |end: &serde_json::Value, key: &str| end.get(key).and_then(serde_json::Value::as_u64).and_then(|f| u32::try_from(f).ok());
    // A match given up from its pause (L+R+A+START) goes on without START: the copy ends there.
    let given_up = frame_at(&end, "gameSetFrame").filter(|_| end.get("endMethod").is_some_and(|m| m == "quit"));
    let until = given_up.unwrap_or(u32::MAX);
    let keep: Vec<usize> = (0..frames.pads.len()).filter(|&f| !pauses.holds(frames.first + f as u32) && frames.first + f as u32 <= until).collect();
    if pauses.0.is_empty() || keep.is_empty() {
        return None;
    }
    for key in ["lastFrame", "finalFrame", "gameSetFrame"] {
        let Some(f) = frame_at(&end, key) else { continue };
        end[key] = pauses.frame_without(f.min(until)).into();
    }
    end.as_object_mut()?.remove("pauses");

    let mut out = data[..header].to_vec();
    let mut written = false;
    for c in &all {
        match &c.kind {
            b"FRMS" if written => {}
            b"FRMS" => {
                out.extend(frames.written(&keep)?);
                written = true;
            }
            // (The fighters' memory of each frame and the buttons after the end: the pack reads neither.)
            b"FTRM" | b"AFTR" | b"ENDG" => {}
            _ => out.extend_from_slice(c.bytes),
        }
    }
    let at = out.len() as u32;
    out.extend(chunk(b"ENDG", last.flags & !FLAG_DEFLATE, serde_json::to_string(&end).ok()?.as_bytes())?);
    let mut trailer = b"BRPT".to_vec();
    trailer.extend_from_slice(&at.to_le_bytes());
    trailer.extend_from_slice(&(frames.first + keep.len() as u32 - 1).to_le_bytes());
    let crc = crc32fast::hash(&trailer);
    trailer.extend_from_slice(&crc.to_le_bytes());
    out.extend(trailer);
    Some((out, pauses))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frms(first: u32, frames: &[(u8, u32)]) -> Vec<u8> {
        let mut raw = first.to_le_bytes().to_vec();
        raw.extend_from_slice(&(frames.len() as u16).to_le_bytes());
        raw.extend_from_slice(&[0b101, 0]);
        for port in 0..2u8 {
            let mut before = [0u8; PAD_SIZE];
            for &(held, _) in frames {
                let mut pad = [0u8; PAD_SIZE];
                // START on the first player's pad when `held` says so, and something of its own.
                pad[2] = if port == 0 { held } else { 0 };
                pad[0x30] = held.wrapping_add(port);
                raw.extend(pad.iter().zip(before).map(|(a, b)| a ^ b));
                before = pad;
            }
        }
        for &(_, sum) in frames {
            raw.extend_from_slice(&sum.to_le_bytes());
        }
        raw.extend_from_slice(&[0, 0]);
        raw
    }

    /// A replay of `frames` (their pads and checksums) in chunks of 4, its ENDG `end`.
    fn file(frames: &[(u8, u32)], end: serde_json::Value) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&[1, 0, 0, 0, 32, 0, 0, 0]);
        out.extend_from_slice(&[0u8; 16]);
        out.extend(chunk(b"INFO", 0, b"{}").unwrap());
        for (i, part) in frames.chunks(4).enumerate() {
            out.extend(chunk(b"FRMS", (i as u32 & 1) | FLAG_CRITICAL, &frms(i as u32 * 4, part)).unwrap());
            out.extend(chunk(b"FTRM", 0, b"memory").unwrap());
        }
        let at = out.len() as u32;
        out.extend(chunk(b"ENDG", 0, end.to_string().as_bytes()).unwrap());
        let mut trailer = b"BRPT".to_vec();
        trailer.extend_from_slice(&at.to_le_bytes());
        trailer.extend_from_slice(&(frames.len() as u32 - 1).to_le_bytes());
        let crc = crc32fast::hash(&trailer);
        trailer.extend_from_slice(&crc.to_le_bytes());
        out.extend(trailer);
        out
    }

    fn read(data: &[u8]) -> (Frames, serde_json::Value) {
        let (_, all) = chunks(data).unwrap();
        let mut frames = Frames::default();
        for c in all.iter().filter(|c| &c.kind == b"FRMS") {
            frames.add(&c.whole().unwrap()).unwrap();
        }
        (frames, serde_json::from_slice(&all.last().unwrap().whole().unwrap()).unwrap())
    }

    #[test]
    fn the_frames_a_pause_stood_still_go_and_start_with_them() {
        // Frames 3..5 and 8 stand still; START opens the first pause at 2 and ends it at 5.
        let frames = [(1, 10), (2, 11), (0x10, 12), (3, 12), (4, 12), (0x11, 12), (6, 13), (7, 14), (8, 14), (9, 15)];
        let data = file(&frames, json!({ "lastFrame": 9, "finalFrame": 7, "gameSetFrame": 4, "winner": 1 }));
        let (cut, pauses) = without_pauses(&data).unwrap();
        assert_eq!(pauses, Pauses(vec![(3, 3), (8, 1)]));
        let (out, end) = read(&cut);
        assert_eq!(out.sums, [10, 11, 12, 13, 14, 15]);
        assert_eq!(out.pads.iter().map(|p| (p[2], p[0x30], p[PAD_SIZE + 0x30])).collect::<Vec<_>>(), [(1, 1, 2), (2, 2, 3), (0, 0x10, 0x11), (6, 6, 7), (7, 7, 8), (9, 9, 10)]);
        assert_eq!(end, json!({ "lastFrame": 5, "finalFrame": 4, "gameSetFrame": 2, "winner": 1 }));
        assert_eq!(&cut[cut.len() - 8..cut.len() - 4], 5u32.to_le_bytes());
        assert!(!cut.windows(4).any(|w| w == b"FTRM"));
        // Where a frame of the player's file is in the copy; one in the pause is the frame it stood at.
        assert_eq!([0, 2, 3, 5, 6, 7, 8, 9].map(|f| pauses.frame_without(f)), [0, 2, 2, 2, 3, 4, 4, 5]);
        // The copy has no pause left.
        assert!(without_pauses(&cut).is_none());
    }

    #[test]
    fn a_wiis_file_lists_its_pauses() {
        // (A checksum every few frames only: 0 is none.)
        let frames = [(1, 0), (2, 11), (0x10, 0), (3, 0), (4, 0), (5, 12), (6, 0)];
        let end = |pauses: serde_json::Value| json!({ "lastFrame": 6, "pauses": pauses });
        let (cut, pauses) = without_pauses(&file(&frames, end(json!([[3, 2]])))).unwrap();
        assert_eq!(pauses, Pauses(vec![(3, 2)]));
        let (out, left) = read(&cut);
        assert_eq!(out.sums, [0, 11, 0, 12, 0]);
        assert_eq!(left, json!({ "lastFrame": 4 }));
        assert!(without_pauses(&file(&frames, end(json!([])))).is_none());
    }

    #[test]
    fn a_match_given_up_from_its_pause_ends_there() {
        let frames = [(1, 10), (0x10, 11), (3, 11), (0x10, 11), (5, 12), (6, 13)];
        let end = json!({ "endMethod": "quit", "lastFrame": 5, "finalFrame": 5, "gameSetFrame": 3 });
        let (cut, _) = without_pauses(&file(&frames, end)).unwrap();
        let (out, left) = read(&cut);
        assert_eq!(out.sums, [10, 11]);
        assert_eq!(left, json!({ "endMethod": "quit", "lastFrame": 1, "finalFrame": 1, "gameSetFrame": 1 }));
    }

    #[test]
    fn files_without_a_pause_and_damaged_ones_stay_as_they_are() {
        let frames: Vec<(u8, u32)> = (0..10).map(|i| (i, 100 + u32::from(i))).collect();
        assert!(without_pauses(&file(&frames, json!({ "lastFrame": 9 }))).is_none());
        let paused = file(&[(1, 5), (2, 5), (3, 6)], json!({ "lastFrame": 2 }));
        assert!(without_pauses(&paused).is_some());
        for n in 0..paused.len() {
            assert!(without_pauses(&paused[..n]).is_none(), "cut at {n}");
        }
        let mut bad = paused.clone();
        bad[100] ^= 1;
        assert!(without_pauses(&bad).is_none());
    }
}
