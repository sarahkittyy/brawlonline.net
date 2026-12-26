//! Brawl "ARC" archives (.pac / .pcs): magic "ARC\0", 0x40-byte header, then 0x20-byte entry headers each
//! followed by the entry data, aligned to 0x20.
//!
//! Layout ported from BrawlLib (BrawlCrate, GPL-3.0): BrawlLib/SSBB/Types/ARC.cs,
//! BrawlLib/SSBB/ResourceNodes/Archives/ARCNode.cs. https://github.com/soopercool101/BrawlCrate
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::IndexMap;

use crate::js::{
    align, index_of_zero, latin1_slice, put_i16be, put_i32be, put_u16be, read_i16be, read_i32be, read_u16be,
    utf16_prefix, write_latin1, Error, Result,
};

pub const ARC_FILE_TYPES: [&str; 9] = [
    "None",
    "MiscData",
    "ModelData",
    "TextureData",
    "AnimationData",
    "SceneData",
    "Type6",
    "GroupedArchive",
    "EffectData",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcEntry {
    /// Stable name: `${type}[${fileIndex}]`, with `#n` appended for duplicates.
    pub name: String,
    pub r#type: i32,
    pub type_name: String,
    pub file_index: i32,
    pub group_index: u8,
    pub redirect_index: i32,
    /// Raw (possibly compressed) entry data.
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcArchive {
    pub name: String,
    pub entries: Vec<ArcEntry>,
}

pub fn is_arc(buf: &[u8]) -> bool {
    buf.len() >= 0x40 && buf[0] == 0x41 && buf[1] == 0x52 && buf[2] == 0x43 && buf[3] == 0
}

pub fn parse_arc(buf: &[u8]) -> Result<ArcArchive> {
    if !is_arc(buf) {
        return Err(Error::new("Not a Brawl ARC archive"));
    }
    let num_files = read_u16be(buf, 6)? as usize;
    let name_end = index_of_zero(buf, 0x10);
    let name = latin1_slice(buf, 0x10, if name_end < 0 || name_end > 0x40 { 0x40 } else { name_end });
    let mut entries = Vec::new();
    let mut seen: IndexMap<String, u32> = IndexMap::new();
    let mut off = 0x40usize;
    for i in 0..num_files {
        if off + 0x20 > buf.len() {
            return Err(Error::new(format!("ARC {name}: entry {i} header out of range")));
        }
        let o = off as i64;
        let r#type = read_i16be(buf, o)? as i32;
        let file_index = read_i16be(buf, o + 2)? as i32;
        let size = read_i32be(buf, o + 4)?;
        let group_index = buf[off + 8];
        let redirect_index = read_i16be(buf, o + 10)? as i32;
        let data_start = off + 0x20;
        if size < 0 || data_start + size as usize > buf.len() {
            return Err(Error::new(format!("ARC {name}: entry {i} data out of range")));
        }
        let size = size as usize;
        let type_name = if r#type >= 0 && (r#type as usize) < ARC_FILE_TYPES.len() {
            ARC_FILE_TYPES[r#type as usize].to_string()
        } else {
            format!("Type{}", r#type)
        };
        let mut entry_name = format!("{type_name}[{file_index}]");
        let dup = seen.get(&entry_name).copied().unwrap_or(0);
        seen.insert(entry_name.clone(), dup + 1);
        if dup > 0 {
            entry_name.push_str(&format!("#{dup}"));
        }
        entries.push(ArcEntry {
            name: entry_name,
            r#type,
            type_name,
            file_index,
            group_index,
            redirect_index,
            data: buf[data_start..data_start + size].to_vec(),
        });
        off = align(data_start + size, 0x20);
    }
    Ok(ArcArchive { name, entries })
}

/// `arc` with each entry's data as `change` makes it (`None`: as it is); the headers stay, but for the sizes. `None`:
/// nothing changed.
pub fn with_changed_entries(arc: &[u8], mut change: impl FnMut(&[u8]) -> Option<Vec<u8>>) -> Result<Option<Vec<u8>>> {
    let entries = parse_arc(arc)?.entries;
    let mut out = arc[..0x40].to_vec();
    let mut changed = false;
    let mut off = 0x40usize;
    for e in &entries {
        let head = out.len();
        out.extend_from_slice(&arc[off..off + 0x20]);
        off = align(off + 0x20 + e.data.len(), 0x20);
        let new = change(&e.data);
        changed |= new.is_some();
        let data = new.as_deref().unwrap_or(&e.data);
        put_i32be(&mut out, data.len() as i32, head + 4);
        out.extend_from_slice(data);
        let end = align(out.len(), 0x20);
        out.resize(end, 0);
    }
    // (What follows the last entry, if anything.)
    out.extend_from_slice(arc.get(off..).unwrap_or_default());
    Ok(changed.then_some(out))
}

pub struct ArcBuildFile<'a> {
    pub r#type: i16,
    pub file_index: i16,
    pub data: &'a [u8],
}

/// Builds an ARC archive (used by tests to make synthetic fixtures).
pub fn build_arc(name: &str, files: &[ArcBuildFile]) -> Vec<u8> {
    let mut out = vec![0u8; 0x40];
    write_latin1(&mut out, "ARC\0", 0);
    put_u16be(&mut out, 0x0101, 4);
    put_u16be(&mut out, files.len() as u16, 6);
    write_latin1(&mut out, &utf16_prefix(name, 47), 0x10);
    for f in files {
        let mut eh = [0u8; 0x20];
        put_i16be(&mut eh, f.r#type, 0);
        put_i16be(&mut eh, f.file_index, 2);
        put_i32be(&mut eh, f.data.len() as i32, 4);
        put_i16be(&mut eh, -1, 10);
        out.extend_from_slice(&eh);
        out.extend_from_slice(f.data);
        let pad = align(f.data.len(), 0x20) - f.data.len();
        out.resize(out.len() + pad, 0);
    }
    out
}
