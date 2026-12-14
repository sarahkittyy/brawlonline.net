//! A Wii WAD's part in a build, as rooms compare games (docs/design/disc-images.md §6): what
//! Dolphin installs and runs, whatever else the file holds.
//!
//! Two WADs of one title often differ as files: the ticket (a console's own, or one made for the
//! WAD), the certificate chain, the footer, a fakesigned TMD's padding. None of it is what the game
//! runs. The TMD says what it runs: the title, its version, the IOS it asks for, its access rights,
//! and every content's ID, index, type, size and SHA-1. Dolphin checks each content against that
//! SHA-1 when it installs the WAD at boot (ES ImportContentEnd), so a WAD whose contents do not
//! match its TMD does not boot at all, and two WADs with the same TMD fields install the same bytes.
//!
//! The port of `mods/wad.ts`.

use ppo_common::node_error::NodeError;
use sha1::{Digest, Sha1};

use crate::hash::hex;

/// The WAD's header (Dolphin's DiscIO/VolumeWad.cpp): eight u32s, big endian.
const HEADER_SIZE: usize = 0x20;
/// Each part of a WAD starts at a multiple of 0x40.
const ALIGN: u64 = 0x40;
/// The TMD's fields (Dolphin's Core/IOS/ES/Formats.h TMDHeader), from its start.
const TMD_IOS_ID: usize = 0x184;
const TMD_TITLE_ID: usize = 0x18c;
const TMD_TITLE_TYPE: usize = 0x194;
const TMD_GROUP_ID: usize = 0x198;
const TMD_ACCESS_RIGHTS: usize = 0x1d8;
const TMD_TITLE_VERSION: usize = 0x1dc;
const TMD_NUM_CONTENTS: usize = 0x1de;
const TMD_BOOT_INDEX: usize = 0x1e0;
const TMD_CONTENTS: usize = 0x1e4;
/// A content's record: u32 ID, u16 index, u16 type, u64 size, its SHA-1.
const CONTENT_SIZE: usize = 0x24;
/// No WAD's TMD is near this (512 contents).
const MAX_TMD_SIZE: usize = TMD_CONTENTS + 512 * CONTENT_SIZE;

pub const NOT_A_WAD: &str = "This file is not a Wii WAD Dolphin can read.";

fn align(n: u64) -> u64 {
    n.div_ceil(ALIGN) * ALIGN
}

fn u32be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `buf.readUInt16BE(offset)`, with Node's error for an offset past the end.
fn read_u16be(b: &[u8], at: usize) -> Result<u16, NodeError> {
    if b.len() < 2 {
        return Err(NodeError::with_code("ERR_BUFFER_OUT_OF_BOUNDS", "Attempt to access memory outside buffer bounds"));
    }
    if at + 2 > b.len() {
        return Err(NodeError::with_code(
            "ERR_OUT_OF_RANGE",
            format!("The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {at}", b.len() - 2),
        ));
    }
    Ok(u16::from_be_bytes([b[at], b[at + 1]]))
}

/// Reads as much of `buf` as the file has at `position` (`file.read(buf, 0, len, position)`).
fn read_full(file: &std::fs::File, buf: &mut [u8], position: u64) -> Result<usize, NodeError> {
    let mut done = 0;
    while done < buf.len() {
        let n = ppo_brawl_assets::fat32::read_at(file, &mut buf[done..], position + done as u64).map_err(|e| NodeError::from_io_call(&e, "read"))?;
        if n == 0 {
            break;
        }
        done += n;
    }
    Ok(done)
}

/// The TMD of the WAD at `wad_path`.
pub async fn read_wad_tmd(wad_path: &str) -> Result<Vec<u8>, NodeError> {
    let wad_path = wad_path.to_owned();
    tokio::task::spawn_blocking(move || read_wad_tmd_sync(&wad_path)).await.expect("read_wad_tmd")
}

/// [`read_wad_tmd`] on this thread.
pub fn read_wad_tmd_sync(wad_path: &str) -> Result<Vec<u8>, NodeError> {
    let file = std::fs::File::open(wad_path).map_err(|e| NodeError::from_io_read_file(&e, wad_path))?;
    let mut header = [0u8; HEADER_SIZE];
    if read_full(&file, &mut header, 0)? < HEADER_SIZE {
        return Err(NodeError::plain(NOT_A_WAD));
    }
    // Dolphin's own test (DiscIO/Volume.cpp TryCreateWAD): a header of 0x20 bytes, type "Is" or "ib".
    let magic = u32be(&header, 0x02);
    let header_size = u32be(&header, 0x00) as u64;
    let cert_size = u32be(&header, 0x08) as u64;
    let ticket_size = u32be(&header, 0x10) as u64;
    let tmd_size = u32be(&header, 0x14) as usize;
    if (magic != 0x00204973 && magic != 0x00206962) || tmd_size < TMD_CONTENTS || tmd_size > MAX_TMD_SIZE {
        return Err(NodeError::plain(NOT_A_WAD));
    }
    let tmd_offset = align(align(align(header_size) + cert_size) + ticket_size);
    let mut tmd = vec![0u8; tmd_size];
    if read_full(&file, &mut tmd, tmd_offset)? < tmd_size {
        return Err(NodeError::plain(NOT_A_WAD));
    }
    if tmd_size < TMD_CONTENTS + read_u16be(&tmd, TMD_NUM_CONTENTS)? as usize * CONTENT_SIZE {
        return Err(NodeError::plain(NOT_A_WAD));
    }
    Ok(tmd)
}

fn sub(b: &[u8], start: usize, end: usize) -> &[u8] {
    let end = end.min(b.len());
    let start = start.min(end);
    &b[start..end]
}

/// The part of a TMD that decides what the machine runs (not its signature or padding).
pub fn wad_identity_of_tmd(tmd: &[u8]) -> Result<String, NodeError> {
    let count = read_u16be(tmd, TMD_NUM_CONTENTS)? as usize;
    let mut hash = Sha1::new();
    hash.update(b"wad-contents-v1\n");
    hash.update(sub(tmd, TMD_IOS_ID, TMD_IOS_ID + 8));
    hash.update(sub(tmd, TMD_TITLE_ID, TMD_TITLE_ID + 8));
    hash.update(sub(tmd, TMD_TITLE_TYPE, TMD_TITLE_TYPE + 4));
    hash.update(sub(tmd, TMD_GROUP_ID, TMD_GROUP_ID + 2));
    hash.update(sub(tmd, TMD_ACCESS_RIGHTS, TMD_ACCESS_RIGHTS + 4));
    hash.update(sub(tmd, TMD_TITLE_VERSION, TMD_TITLE_VERSION + 2));
    hash.update(sub(tmd, TMD_NUM_CONTENTS, TMD_NUM_CONTENTS + 2));
    hash.update(sub(tmd, TMD_BOOT_INDEX, TMD_BOOT_INDEX + 2));
    hash.update(sub(tmd, TMD_CONTENTS, TMD_CONTENTS + count * CONTENT_SIZE));
    Ok(hex(&hash.finalize()))
}

/// The WAD's part in a build (above).
pub async fn wad_identity(wad_path: &str) -> Result<String, NodeError> {
    wad_identity_of_tmd(&read_wad_tmd(wad_path).await?)
}

/// `/\.wad$/i`.
pub fn is_wad_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 4 && b[b.len() - 4..].eq_ignore_ascii_case(b".wad")
}
