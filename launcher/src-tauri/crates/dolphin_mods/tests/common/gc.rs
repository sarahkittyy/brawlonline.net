//! GameCube save helpers: a save's directory entry, a `.gci`, a memory card image.

use ppo_dolphin_mods::gc_save::{DENTRY_SIZE, GC_BLOCK_SIZE};

#[derive(Debug, Clone)]
pub struct Save {
    pub game: String,
    pub maker: Option<String>,
    pub name: String,
    pub modified: Option<u32>,
    pub blocks: usize,
    pub fill: u8,
}

/// Latin-1 text written into a buffer at `at` (Buffer.write(.., "latin1"): cut at the end).
fn write_latin1(buf: &mut [u8], text: &str, at: usize) {
    for (i, c) in text.chars().enumerate() {
        if at + i >= buf.len() {
            break;
        }
        buf[at + i] = c as u32 as u8;
    }
}

/// A save's directory entry as a GameCube card keeps it (Dolphin's DEntry).
pub fn entry(save: &Save, first_block: u16) -> Vec<u8> {
    let mut e = vec![0u8; DENTRY_SIZE];
    write_latin1(&mut e, &save.game, 0);
    // (Buffer.write(text, 4) writes as much as fits the buffer: a long maker runs on.)
    write_latin1(&mut e, save.maker.as_deref().unwrap_or("01"), 4);
    e[6] = 0xff;
    write_latin1(&mut e, &save.name, 8);
    e[0x28..0x2c].copy_from_slice(&save.modified.unwrap_or(1000).to_be_bytes());
    e[0x36..0x38].copy_from_slice(&first_block.to_be_bytes());
    e[0x38..0x3a].copy_from_slice(&(save.blocks as u16).to_be_bytes());
    e[0x3a..0x3c].copy_from_slice(&0xffffu16.to_be_bytes());
    e
}

pub fn block(fill: u8, i: usize) -> Vec<u8> {
    vec![((fill as usize + i) & 0xff) as u8; GC_BLOCK_SIZE]
}

pub fn gci(save: &Save) -> Vec<u8> {
    let mut out = entry(save, 5);
    for i in 0..save.blocks {
        out.extend(block(save.fill, i));
    }
    out
}

/// A 59-block card (64 blocks, 512 KB) with `saves` placed at `places` (each save's blocks, in
/// order, linked through the block map), the directory in block 1 or (`backup_newer`) block 2.
pub fn card(saves: &[Save], places: &[Vec<usize>], backup_newer: bool) -> Vec<u8> {
    card_sized(saves, places, backup_newer, 64)
}

/// [`card`] of `total` blocks (as gc_saves.json's cards were made).
pub fn card_sized(saves: &[Save], places: &[Vec<usize>], backup_newer: bool, total: usize) -> Vec<u8> {
    let mut c = vec![0u8; total * GC_BLOCK_SIZE];
    let mut dir = vec![0xffu8; GC_BLOCK_SIZE];
    let mut bat = vec![0u8; GC_BLOCK_SIZE];
    for (i, save) in saves.iter().enumerate() {
        dir[i * DENTRY_SIZE..(i + 1) * DENTRY_SIZE].copy_from_slice(&entry(save, places[i][0] as u16));
        for (j, &b) in places[i].iter().enumerate() {
            c[b * GC_BLOCK_SIZE..(b + 1) * GC_BLOCK_SIZE].copy_from_slice(&block(save.fill, j));
            let next: u16 = if j + 1 < places[i].len() { places[i][j + 1] as u16 } else { 0xffff };
            let at = 0xa + (b - 5) * 2;
            bat[at..at + 2].copy_from_slice(&next.to_be_bytes());
        }
    }
    let mut empty_dir = vec![0xffu8; GC_BLOCK_SIZE];
    dir[0x1ffa..0x1ffc].copy_from_slice(&5i16.to_be_bytes());
    empty_dir[0x1ffa..0x1ffc].copy_from_slice(&4i16.to_be_bytes());
    bat[4..6].copy_from_slice(&5i16.to_be_bytes());
    let (d1, d2) = if backup_newer { (&empty_dir, &dir) } else { (&dir, &empty_dir) };
    c[GC_BLOCK_SIZE..2 * GC_BLOCK_SIZE].copy_from_slice(d1);
    c[2 * GC_BLOCK_SIZE..3 * GC_BLOCK_SIZE].copy_from_slice(d2);
    c[3 * GC_BLOCK_SIZE..4 * GC_BLOCK_SIZE].copy_from_slice(&bat);
    c[4 * GC_BLOCK_SIZE..5 * GC_BLOCK_SIZE].copy_from_slice(&bat);
    c
}

/// A save of a golden file's spec.
pub fn save_of(v: &serde_json::Value) -> Save {
    Save {
        game: v["game"].as_str().unwrap().to_owned(),
        maker: v["maker"].as_str().map(str::to_owned),
        name: v["name"].as_str().unwrap().to_owned(),
        modified: v["modified"].as_u64().map(|m| m as u32),
        blocks: v["blocks"].as_u64().unwrap() as usize,
        fill: v["fill"].as_u64().unwrap() as u8,
    }
}

fn patch_cut(mut data: Vec<u8>, spec: &serde_json::Value) -> Vec<u8> {
    for p in spec["patches"].as_array().unwrap() {
        data[p[0].as_u64().unwrap() as usize] = p[1].as_u64().unwrap() as u8;
    }
    if let Some(cut) = spec["cut"].as_u64() {
        data.truncate(cut as usize);
    }
    data
}

/// A card image as gc_saves.json's `spec` describes it.
pub fn card_of(spec: &serde_json::Value) -> Vec<u8> {
    let saves: Vec<Save> = spec["saves"].as_array().unwrap().iter().map(save_of).collect();
    let places: Vec<Vec<usize>> = spec["places"].as_array().unwrap().iter().map(|p| p.as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as usize).collect()).collect();
    patch_cut(card_sized(&saves, &places, spec["backupNewer"].as_bool().unwrap(), spec["total"].as_u64().unwrap() as usize), spec)
}

/// A `.gci` as gc_saves.json's `spec` describes it.
pub fn gci_of(spec: &serde_json::Value) -> Vec<u8> {
    let mut g = gci(&save_of(&spec["save"]));
    g.extend(std::iter::repeat(7u8).take(spec["extra"].as_u64().unwrap() as usize));
    patch_cut(g, spec)
}
