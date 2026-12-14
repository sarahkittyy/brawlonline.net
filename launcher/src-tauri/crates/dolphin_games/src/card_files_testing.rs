//! games/card_files_testing.ts: test helpers for card_files.rs, a card.files and its pack as
//! tools/games/games.py writes them. (Deflated with flate2, not Node's zlib: the bytes of a list or
//! pack differ from the TypeScript's, what they hold does not.)

use crate::card_files::{fat_file_runs, file_piece_runs, parse_card_files, Run, FILE_PIECE};
use crate::pack::chunk_hash;
use ppo_brawl_assets::fat32::{BufferReader, FatImage};
use std::collections::HashMap;
use std::io::Write;

const REST: u64 = 64 * 1024;

/// What a piece of an older pack is: `{ offset, length, stored }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub offset: u64,
    pub length: u64,
    pub stored: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corrupt {
    Overlap,
    Gap,
}

fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A card.files and its pack (`{ list, pack }`), as games.py's `card_layout` and `pack_files`
/// write them. `known`: pieces in the packs before this one (pack 0); this one's new pieces go in pack 1.
pub fn make_list(image: &[u8], known: &HashMap<String, Known>, corrupt: Option<Corrupt>) -> (Vec<u8>, Vec<u8>) {
    let mut fat = FatImage::from_reader(BufferReader::new(image.to_vec())).expect("a FAT image");
    let files = fat_file_runs(&mut fat).expect("its files");
    let mut layout: Vec<Vec<Run>> = file_piece_runs(&files);
    let mut covered: Vec<Run> = files.iter().flat_map(|f| f.runs.iter().copied()).collect();
    covered.sort_by(|a, b| a.0.cmp(&b.0));
    let mut at = 0u64;
    let mut gaps: Vec<Run> = Vec::new();
    for (o, n) in covered {
        if o > at {
            gaps.push((at, o - at));
        }
        at = at.max(o + n);
    }
    if at < image.len() as u64 {
        gaps.push((at, image.len() as u64 - at));
    }
    let mut window: i64 = -1;
    for (mut o, mut n) in gaps {
        while n > 0 {
            let w = (o / REST) as i64;
            let take = n.min((w as u64 + 1) * REST - o);
            if w != window {
                window = w;
                layout.push(Vec::new());
            }
            layout.last_mut().unwrap().push((o, take));
            o += take;
            n -= take;
        }
    }
    if corrupt == Some(Corrupt::Overlap) {
        layout[0] = vec![(layout[0][0].0, layout[0][0].1)];
        let first = layout[0][0].0;
        layout.push(vec![(first, 1)]);
    }
    if corrupt == Some(Corrupt::Gap) {
        layout.pop();
    }
    struct P {
        hash: [u8; 16],
        bytes: u64,
        zero: bool,
        places: Vec<Vec<Run>>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut pieces: HashMap<String, P> = HashMap::new();
    for runs in layout {
        let data: Vec<u8> = runs.iter().flat_map(|&(o, n)| image[o as usize..(o + n) as usize].iter().copied()).collect();
        let hash = chunk_hash(&data);
        let key = hex(&hash);
        let p = pieces.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            P { hash, bytes: data.len() as u64, zero: data.iter().all(|b| *b == 0), places: Vec::new() }
        });
        p.places.push(runs);
    }
    let mut pack_parts: Vec<u8> = Vec::new();
    let mut out: Vec<u8> = vec![0u8; 32];
    out[0..4].copy_from_slice(b"BOGF");
    out[4..8].copy_from_slice(&1u32.to_le_bytes());
    out[8..16].copy_from_slice(&(image.len() as u64).to_le_bytes());
    out[16..20].copy_from_slice(&2u32.to_le_bytes());
    out[20..24].copy_from_slice(&(pieces.len() as u32).to_le_bytes());
    out[24..28].copy_from_slice(&(FILE_PIECE as u32).to_le_bytes());
    out[28..32].copy_from_slice(&(REST as u32).to_le_bytes());
    for key in &order {
        let p = &pieces[key];
        let mut rec = vec![0u8; 40];
        rec[0..16].copy_from_slice(&p.hash);
        rec[16..20].copy_from_slice(&(p.bytes as u32).to_le_bytes());
        let (mut pack, mut offset, mut length, mut stored) = (0xffffu16, 0u64, 0u64, false);
        if !p.zero {
            if let Some(old) = known.get(key) {
                pack = 0;
                (offset, length, stored) = (old.offset, old.length, old.stored);
            } else {
                let data: Vec<u8> = p.places[0].iter().flat_map(|&(o, n)| image[o as usize..(o + n) as usize].iter().copied()).collect();
                let packed = deflate_raw(&data);
                stored = packed.len() >= data.len();
                let bytes = if stored { data } else { packed };
                pack = 1;
                offset = pack_parts.len() as u64;
                length = bytes.len() as u64;
                pack_parts.extend_from_slice(&bytes);
            }
        }
        rec[20..22].copy_from_slice(&pack.to_le_bytes());
        rec[22..24].copy_from_slice(&(stored as u16).to_le_bytes());
        rec[24..28].copy_from_slice(&(length as u32).to_le_bytes());
        rec[28..36].copy_from_slice(&offset.to_le_bytes());
        rec[36..40].copy_from_slice(&(p.places.len() as u32).to_le_bytes());
        out.extend_from_slice(&rec);
        for runs in &p.places {
            out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
            for &(o, len) in runs {
                out.extend_from_slice(&o.to_le_bytes());
                out.extend_from_slice(&(len as u32).to_le_bytes());
            }
        }
    }
    (deflate(&out), pack_parts)
}

/// Every piece of a list and where it is in pack 1 (the release's own), for the next release's `known`.
pub fn known_of(list: &[u8]) -> HashMap<String, Known> {
    let mut known = HashMap::new();
    for p in parse_card_files(list).expect("a list").pieces {
        if p.pack == 1 {
            known.insert(hex(&p.hash), Known { offset: p.pack_offset, length: p.packed_length, stored: p.stored });
        }
    }
    known
}
