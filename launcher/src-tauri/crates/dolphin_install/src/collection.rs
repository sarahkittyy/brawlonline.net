//! The trophies, stickers and Subspace saves in a Brawl save (docs/game-code.md section 13, the save prompt).
//!
//! P+'s save template is the save its Dolphin puts in a netplay session, where nobody keeps anything: 99 of every trophy
//! and sticker, and three finished Subspace saves ("TABOO"). Played offline, P+ itself starts a player with none. The
//! launcher makes that template the player's own save (brawl_save), so [`without_collection`] takes them out of it. The
//! rest of it stays: the unlocks (vBrawl announces every character without them), the tags, the rules.
//!
//! vBrawl's and Combo Mode's codes write 99 of everything into the game's memory every frame ("Have all Trophies", "Have
//! all Stickers"), and Home plays them on the same save as Project+. So [`keep_collection`] keeps the player's own beside
//! the save, before each start, and puts it back when it finds the codes' instead.
//!
//! `autosv0.bin` / `autosv1.bin` (one file twice): two bytes, flags and count, for each of the trophies and stickers, and
//! two bits for each trophy after them; the file's CRC-32 (big-endian) at its end. `advsv0.bin` / `advsv1.bin`: 51 Subspace
//! saves, each ending in the CRC-32 of the rest of it, and 4 zeros.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::brawl_save::brawl_save_dir;
use crate::error::InstallResult;
use crate::fsx;
use ppo_dolphin_base::node_path;

const RECORD_FILES: [&str; 2] = ["autosv0.bin", "autosv1.bin"];
const RECORD_SIZE: usize = 0xc680;
const RECORD_CRC: usize = 0xc67c;
/// The trophies' and stickers' flags and counts, and the trophies' marks.
const COLLECTION: [(usize, usize); 2] = [(0x848, 0x1530), (0x15b0, 0x163c)];
/// Where the codes write: 546 trophies and 700 stickers, two bytes each.
const FILLED: [(usize, usize); 2] = [(0x848, 0x848 + 546 * 2), (0xd60, 0xd60 + 700 * 2)];
/// What they write, a count no player gets for nearly every one of them.
const FILLED_COUNT: u8 = 99;

const SUBSPACE_FILES: [&str; 2] = ["advsv0.bin", "advsv1.bin"];
const SUBSPACE_SLOT: usize = 0x4934;
const SUBSPACE_SIZE: usize = SUBSPACE_SLOT * 51 + 4;

/// In the User folder: the player's own collection, as last seen.
const KEPT: &str = "SaveCollection.bin";

fn is_whole_record(bytes: &[u8]) -> bool {
    bytes.len() == RECORD_SIZE && bytes[RECORD_CRC..] == crc32fast::hash(&bytes[..RECORD_CRC]).to_be_bytes()
}

fn collection_of(record: &[u8]) -> Vec<u8> {
    COLLECTION.iter().flat_map(|&(from, to)| &record[from..to]).copied().collect()
}

fn set_collection(record: &mut [u8], collection: &[u8]) {
    let mut at = 0;
    for (from, to) in COLLECTION {
        record[from..to].copy_from_slice(&collection[at..at + to - from]);
        at += to - from;
    }
    let crc = crc32fast::hash(&record[..RECORD_CRC]);
    record[RECORD_CRC..].copy_from_slice(&crc.to_be_bytes());
}

/// Whether the codes wrote this collection: 99 or more of at least 19 in 20 (the game goes on counting from there, and
/// Subspace uses stickers up).
fn is_filled(record: &[u8]) -> bool {
    let counts = FILLED.iter().flat_map(|&(from, to)| record[from..to].chunks_exact(2).map(|pair| pair[1]));
    let (all, full) = counts.fold((0, 0), |(all, full), count| (all + 1, full + usize::from(count >= FILLED_COUNT)));
    full * 20 >= all * 19
}

/// The template's file `name` for a player's own save: no trophies, stickers or Subspace saves. `None`: as it is (another
/// file, or not one of the size and checksum the game writes).
pub fn without_collection(name: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let name = name.to_lowercase();
    if RECORD_FILES.contains(&name.as_str()) && is_whole_record(bytes) {
        let mut out = bytes.to_vec();
        set_collection(&mut out, &vec![0; collection_of(bytes).len()]);
        return Some(out);
    }
    if SUBSPACE_FILES.contains(&name.as_str()) && bytes.len() == SUBSPACE_SIZE {
        let mut slot = vec![0; SUBSPACE_SLOT];
        let crc = crc32fast::hash(&slot[..SUBSPACE_SLOT - 4]);
        slot[SUBSPACE_SLOT - 4..].copy_from_slice(&crc.to_be_bytes());
        let mut out = slot.repeat(51);
        out.extend([0; 4]);
        return Some(out);
    }
    None
}

/// Before a game starts on the player's save in `nand_root`: keeps its trophies and stickers in `user_folder`, or, when
/// vBrawl's or Combo Mode's codes have written 99 of everything since, puts the kept ones back. A save that had 99 of
/// everything before anything was kept stays as it is. Returns whether they were put back. Run while no game uses it.
pub async fn keep_collection(user_folder: &str, nand_root: &str) -> InstallResult<bool> {
    let dir = brawl_save_dir(nand_root);
    let mut records = Vec::new();
    for name in RECORD_FILES {
        let file = node_path::join(&[&dir, name]);
        if let Ok(bytes) = fsx::read_file(&file).await {
            if is_whole_record(&bytes) {
                records.push((file, bytes));
            }
        }
    }
    // The game writes both one after the other: the same, or one of them a save older.
    let Some((_, record)) = records.first() else {
        return Ok(false);
    };
    let kept_file = node_path::join(&[user_folder, KEPT]);
    let kept = fsx::read_file(&kept_file).await.ok();
    let own = collection_of(record);
    if !is_filled(record) {
        if kept.as_deref() != Some(&own[..]) {
            replace(&kept_file, &own).await?;
        }
        return Ok(false);
    }
    let Some(kept) = kept.filter(|k| k.len() == own.len()) else {
        return Ok(false);
    };
    for (file, mut bytes) in records {
        set_collection(&mut bytes, &kept);
        replace(&file, &bytes).await?;
    }
    Ok(true)
}

/// Written whole beside `file`, then renamed over it.
async fn replace(file: &str, bytes: &[u8]) -> InstallResult<()> {
    let temp = format!("{file}.writing");
    fsx::write_file(&temp, bytes).await?;
    fsx::rename(&temp, file).await?;
    Ok(())
}
