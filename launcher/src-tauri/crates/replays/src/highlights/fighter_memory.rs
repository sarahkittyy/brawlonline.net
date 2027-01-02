//! A spectated game's fighter memory, which stats and highlights are made from.
//!
//! A live game's stream leaves it out (docs/design/spectating.md §2), so the file the game is watched from has none.
//! The playback game runs every frame of the match and writes what it reads to `<game>.brep.fighters`
//! (Core/Rollback/ReplayRecorder.h WatchFighters): a replay file's header with the game's id, FTSP, and the FTRM
//! chunks of the same frames as the stream's FRMS chunks. Here they go into the copy the launcher keeps, each where
//! the players' own recordings have it. (Against those only addresses, object ids and bytes the game never wrote
//! differ.)

use std::io::Read;

use crate::replay_format::{crc32, u32_le};

const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];
const HEADER_SIZE: usize = 32;
const CHUNK_HEADER_SIZE: usize = 20;
const TRAILER_SIZE: usize = 16;
const FLAG_DEFLATE: u32 = 1;

/// Where the playback game puts the fighter memory of the spectated game `source`, once all of it is there.
pub fn fighters_path(source: &str) -> String {
    format!("{source}.fighters")
}

/// ... and while the game is still played, or its last frames are being written.
pub fn unfinished_path(source: &str) -> String {
    format!("{}.part", fighters_path(source))
}

/// A whole chunk as the file stores it, its header included.
struct Chunk<'a> {
    kind: &'a [u8],
    bytes: &'a [u8],
}

impl Chunk<'_> {
    /// A chunk of frames' first frame and how many it has: FRMS has a u16 count, FTRM a u32.
    fn frames(&self) -> Option<(u32, u32)> {
        let stored = &self.bytes[CHUNK_HEADER_SIZE..];
        let mut raw = [0u8; 8];
        if u32_le(self.bytes, 4) & FLAG_DEFLATE != 0 {
            flate2::read::ZlibDecoder::new(stored).read_exact(&mut raw).ok()?;
        } else {
            raw.copy_from_slice(stored.get(..8)?);
        }
        let count = if self.kind == b"FRMS" { u32::from(u16::from_le_bytes([raw[4], raw[5]])) } else { u32_le(&raw, 4) };
        Some((u32_le(&raw, 0), count))
    }
}

/// The chunks of `data` up to `end`; `None` when one is damaged or cut.
fn chunks(data: &[u8], end: usize) -> Option<Vec<Chunk<'_>>> {
    if data.len() < HEADER_SIZE || data[..8] != MAGIC {
        return None;
    }
    let mut at = u32_le(data, 12) as usize;
    if at < HEADER_SIZE {
        return None;
    }
    let mut out = Vec::new();
    while at < end {
        let head = data.get(at..at + CHUNK_HEADER_SIZE)?;
        let next = (at + CHUNK_HEADER_SIZE).checked_add(u32_le(head, 8) as usize)?;
        if next > end || crc32(&data[at + CHUNK_HEADER_SIZE..next]) != u32_le(head, 16) {
            return None;
        }
        out.push(Chunk { kind: &data[at..at + 4], bytes: &data[at..next] });
        at = next;
    }
    (at == end).then_some(out)
}

/// Whether the whole replay `game` has fighter memory already.
pub fn has_fighters(game: &[u8]) -> bool {
    game.len() > TRAILER_SIZE && chunks(game, game.len() - TRAILER_SIZE).is_some_and(|all| all.iter().any(|c| c.kind == b"FTRM"))
}

/// The whole replay `game` with the fighter memory of `fighters`: FTSP after SETP, each FTRM after the FRMS of the same
/// frames. An error when they are not of one game, or not of the same frames: a part of them would give wrong stats.
pub fn with_fighters(game: &[u8], fighters: &[u8]) -> Result<Vec<u8>, &'static str> {
    if game.len() < HEADER_SIZE + TRAILER_SIZE || fighters.len() < HEADER_SIZE {
        return Err("too short");
    }
    if game[16..32] != fighters[16..32] {
        return Err("the fighter memory is another game's");
    }
    let end = game.len() - TRAILER_SIZE;
    let trailer = &game[end..];
    if &trailer[..4] != b"BRPT" || u32_le(trailer, 12) != crc32(&trailer[..12]) {
        return Err("the game is not whole");
    }
    let all = chunks(game, end).ok_or("the game is damaged")?;
    let read = chunks(fighters, fighters.len()).ok_or("the fighter memory is damaged")?;
    let spec = read.iter().find(|c| c.kind == b"FTSP").ok_or("the fighter memory doesn't say what it is")?;
    let mut memory = read.iter().filter(|c| c.kind == b"FTRM");

    let mut out = Vec::with_capacity(game.len() + fighters.len());
    out.extend_from_slice(&game[..u32_le(game, 12) as usize]);
    let mut spec_in = false;
    let mut endg_at = None;
    for chunk in &all {
        if chunk.kind == b"FTRM" || chunk.kind == b"FTSP" {
            return Err("the game has fighter memory");
        }
        // (A file without SETP: before the first frames all the same.)
        if chunk.kind == b"FRMS" && !spec_in {
            out.extend_from_slice(spec.bytes);
            spec_in = true;
        }
        if chunk.kind == b"ENDG" {
            endg_at = Some(out.len() as u32);
        }
        out.extend_from_slice(chunk.bytes);
        if chunk.kind == b"SETP" && !spec_in {
            out.extend_from_slice(spec.bytes);
            spec_in = true;
        }
        if chunk.kind == b"FRMS" {
            let same = memory.next().filter(|m| m.frames().is_some() && m.frames() == chunk.frames());
            out.extend_from_slice(same.ok_or("the fighter memory is of other frames")?.bytes);
        }
    }
    if memory.next().is_some() {
        return Err("the fighter memory is of other frames");
    }
    // The trailer says where ENDG is.
    let mut new_trailer = trailer[..12].to_vec();
    new_trailer[4..8].copy_from_slice(&endg_at.ok_or("the game has no end")?.to_le_bytes());
    new_trailer.extend_from_slice(&crc32(&new_trailer).to_le_bytes());
    out.extend_from_slice(&new_trailer);
    Ok(out)
}
