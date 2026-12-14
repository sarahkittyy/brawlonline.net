//! spectate/live_game_file.ts.
//!
//! A spectated game written as the replay it arrives as (docs/design/spectating.md §3.3): the
//! .brep header, then each chunk exactly as mm relays it (the 20-byte chunk header and the stored
//! bytes, docs/spectate-protocol.md), then, once the game has ended, the trailer. The playback
//! Dolphin follows the file as it grows (`mirror`); it reads it as it reads any replay, with every
//! check, so nothing here is trusted beyond what it takes to write the trailer. Once ended, the
//! file is a whole replay (dolphin/Source/Core/Core/Rollback/ReplayFile.h).
//!
//! As in the TypeScript, every write is one write to the file with nothing held back here (the
//! header, each chunk, the trailer), and nothing is synced: Dolphin reads what the system has.

use crate::js::{out_of_range_u32, JsError};
use flate2::{Decompress, FlushDecompress, Status};
use ppo_common::node_error::NodeError;
use ppo_ipc::IpcError;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];
const HEADER_SIZE: usize = 32;
const CHUNK_HEADER_SIZE: usize = 20;
const FLAG_DEFLATE: u32 = 1;
/// ReplayFile.h's MAX_FRAME_CHUNK: a raw FRMS is no larger.
const MAX_FRAME_CHUNK: usize = 1 << 20;

pub struct LiveGameFile {
    handle: Option<File>,
    path: String,
    at: f64,
    endg_at: f64,
    last_frame: f64,
    done: bool,
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// `/^[0-9a-f]{32}$/i`
fn is_game_id(uid: &str) -> bool {
    uid.len() == 32 && uid.bytes().all(|c| c.is_ascii_hexdigit())
}

/// `buffer.writeUInt32LE(value, at)`
fn write_u32_le(buffer: &mut [u8], value: f64, at: usize) -> Result<(), JsError> {
    if !(0.0..=4_294_967_295.0).contains(&value) {
        return Err(out_of_range_u32(value));
    }
    buffer[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
    Ok(())
}

impl LiveGameFile {
    /// Creates (or replaces) `path` with the header for the game `uid` (32 hex characters).
    pub async fn create(path: &str, uid: &str) -> Result<LiveGameFile, JsError> {
        if !is_game_id(uid) {
            return Err(IpcError::new("bad game id"));
        }
        let mut header = [0u8; HEADER_SIZE];
        header[..8].copy_from_slice(&MAGIC);
        header[8..10].copy_from_slice(&1u16.to_le_bytes()); // format major
        header[10..12].copy_from_slice(&0u16.to_le_bytes()); // minor
        header[12..16].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        for (i, pair) in uid.as_bytes().chunks(2).enumerate() {
            let hex = std::str::from_utf8(pair).expect("hex digits");
            header[16 + i] = u8::from_str_radix(hex, 16).expect("hex digits");
        }
        let mut handle = File::create(path).await.map_err(|err| NodeError::from_io(&err, "open", path))?;
        write(&mut handle, &header).await?;
        Ok(LiveGameFile { handle: Some(handle), path: path.to_owned(), at: HEADER_SIZE as f64, endg_at: -1.0, last_frame: -1.0, done: false })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// The bytes written so far.
    pub fn size(&self) -> f64 {
        self.at
    }

    /// Ended or closed: nothing more is written.
    pub fn ended(&self) -> bool {
        self.done
    }

    /// Appends one chunk as relayed. A chunk that isn't one (its header and length disagree) is refused.
    pub async fn append(&mut self, chunk: &[u8]) -> Result<(), JsError> {
        if self.done {
            return Err(IpcError::new("the game has ended"));
        }
        if chunk.len() < CHUNK_HEADER_SIZE || u32_le(chunk, 8).map(|n| n as usize) != Some(chunk.len() - CHUNK_HEADER_SIZE) {
            return Err(IpcError::new("not a replay chunk"));
        }
        let kind = &chunk[..4];
        if kind == b"FRMS" {
            if let Some(last) = frms_last_frame(chunk) {
                self.last_frame = last;
            }
        } else if kind == b"ENDG" {
            self.endg_at = self.at;
        }
        write(self.handle.as_mut().expect("open until done"), chunk).await?;
        self.at += chunk.len() as f64;
        Ok(())
    }

    /// The game's end: the trailer (when its ENDG came), and the file is closed.
    pub async fn end(&mut self) -> Result<(), JsError> {
        if self.done {
            return Ok(());
        }
        self.done = true;
        if self.endg_at >= 0.0 && self.last_frame >= 0.0 {
            let mut trailer = [0u8; 16];
            trailer[..4].copy_from_slice(b"BRPT");
            write_u32_le(&mut trailer, self.endg_at, 4)?;
            write_u32_le(&mut trailer, self.last_frame, 8)?;
            let crc = crc32fast::hash(&trailer[..12]);
            trailer[12..].copy_from_slice(&crc.to_le_bytes());
            write(self.handle.as_mut().expect("open until done"), &trailer).await?;
            self.at += trailer.len() as f64;
        }
        self.close_handle().await
    }

    /// Closes the file where it is (a stream left before the game's end).
    pub async fn close(&mut self) -> Result<(), JsError> {
        if !self.done {
            self.done = true;
            self.close_handle().await?;
        }
        Ok(())
    }

    async fn close_handle(&mut self) -> Result<(), JsError> {
        if let Some(handle) = self.handle.take() {
            // Nothing of ours is waiting to be written; the handle is given back when this returns.
            drop(handle.into_std().await);
        }
        Ok(())
    }
}

/// `handle.write(bytes)`: one write, done when this returns.
async fn write(handle: &mut File, bytes: &[u8]) -> Result<(), JsError> {
    let done = async {
        handle.write_all(bytes).await?;
        handle.flush().await
    };
    done.await.map_err(|err| NodeError::from_io_call(&err, "write").into())
}

/// `inflateSync(stored, { maxOutputLength: MAX_FRAME_CHUNK })`, or `None` where it throws: a
/// stream that is not zlib's, one that stops before its end, more than the limit.
fn inflate(stored: &[u8]) -> Option<Vec<u8>> {
    let mut inflater = Decompress::new(true);
    let mut out: Vec<u8> = Vec::with_capacity(64 * 1024);
    loop {
        if out.len() == out.capacity() {
            out.reserve(out.capacity().min(MAX_FRAME_CHUNK));
        }
        let (before_in, before_out) = (inflater.total_in(), inflater.total_out());
        let status = inflater.decompress_vec(&stored[before_in as usize..], &mut out, FlushDecompress::None).ok()?;
        if out.len() > MAX_FRAME_CHUNK {
            return None;
        }
        match status {
            Status::StreamEnd => return Some(out),
            Status::Ok | Status::BufError => {
                // Nothing read and nothing written with room for both: the stream stops short.
                if inflater.total_in() == before_in && inflater.total_out() == before_out {
                    return None;
                }
            }
        }
    }
}

/// An FRMS chunk's last frame (`first_frame + count - 1`), or null if it doesn't read.
pub fn frms_last_frame(chunk: &[u8]) -> Option<f64> {
    let flags = u32_le(chunk, 4)?;
    let raw_len = u32_le(chunk, 12)? as usize;
    if !(8..=MAX_FRAME_CHUNK).contains(&raw_len) {
        return None;
    }
    let stored = chunk.get(CHUNK_HEADER_SIZE..).unwrap_or(&[]);
    let inflated;
    let raw = if flags & FLAG_DEFLATE != 0 {
        inflated = inflate(stored)?;
        &inflated[..]
    } else {
        stored
    };
    if raw.len() < 8 {
        return None;
    }
    let first = f64::from(u32_le(raw, 0)?);
    let count = f64::from(u16::from_le_bytes([raw[4], raw[5]]));
    (count > 0.0).then(|| first + count - 1.0)
}
