//! pplus_card_blocks.ts: the block list of Project+'s unchanged sd.raw (card_build.rs), the first
//! 8 bytes of each 256 KiB block's SHA-256 in order. pplus_card_blocks.bin is the original's HASHES
//! decoded from base64 (64,000 bytes, SHA-256 896da4add2387d878e93657a62d7dcada24297bb5f4d7ed6fa411b248427eada).

use crate::card_build::CardBlocks;
use std::borrow::Cow;

static HASHES: &[u8] = include_bytes!("pplus_card_blocks.bin");

/// `PPLUS_CARD_BLOCKS`.
pub fn pplus_card_blocks() -> CardBlocks {
    CardBlocks {
        sha256: Cow::Borrowed("c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a"),
        bytes: 2_097_152_000,
        block_bytes: 262_144,
        hash_bytes: 8,
        url: Cow::Borrowed("https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/download/v3.2.1/sd.raw"),
        hashes: Cow::Borrowed(HASHES),
    }
}
