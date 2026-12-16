//! NW4R sound archives (BRSAR, magic "RSAR"): the SYMB (names), INFO (sounds, files, groups) and FILE blocks.
//!
//! A sound entry names a file (an RWSD for wave sounds, an RSEQ for sequences) and, for wave sounds, the index of its
//! entry inside that RWSD. A file is stored inside one or more groups: each group has a header area (the files'
//! headers back to back) and a wave data area (the files' sample data), both at absolute offsets in the archive.
//!
//! Layout ported from BrawlLib (BrawlCrate, GPL-3.0): BrawlLib/SSBB/Types/Audio/RSAR.cs,
//! BrawlLib/SSBB/ResourceNodes/RSAR/*. https://github.com/soopercool101/BrawlCrate
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js::{
    align, c_string, copy_into, latin1_bytes, latin1_slice, put_i32be, put_u16be, put_u32be, read_i32be, read_u16be,
    read_u32be, write_latin1, Error, Result,
};

/// `SoundType`'s members.
pub mod sound_type {
    pub const SEQUENCE: u32 = 1;
    pub const STREAM: u32 = 2;
    pub const WAVE: u32 = 3;
}

/// `SOUND_TYPE_NAMES[type]`.
pub fn sound_type_name(sound_type: u32) -> Option<&'static str> {
    match sound_type {
        1 => Some("SEQ"),
        2 => Some("STRM"),
        3 => Some("WAVE"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrsarSound {
    pub id: usize,
    /// SYMB name (e.g. "snd_se_..."), or `sound_<id>` when the archive has no symbols.
    pub name: String,
    pub file_id: i32,
    pub player_id: i32,
    pub volume: u32,
    pub sound_type: u32,
    /// Wave sounds: entry index inside the RWSD. Sequences: the label/data id. -1 otherwise.
    pub index: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrsarFilePosition {
    pub group_id: i32,
    pub index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrsarFile {
    pub id: usize,
    pub header_length: u32,
    pub data_length: u32,
    /// External file path (streams), relative to the sound folder.
    pub external_name: Option<String>,
    /// Where the file is stored: (group, item index) pairs.
    pub positions: Vec<BrsarFilePosition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BrsarGroupItem {
    pub file_id: i32,
    /// Relative to the group's header offset.
    pub header_offset: u32,
    pub header_length: u32,
    /// Relative to the group's wave data offset.
    pub data_offset: u32,
    pub data_length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrsarGroup {
    pub id: usize,
    pub name: Option<String>,
    /// Absolute offsets into the archive.
    pub header_offset: u32,
    pub header_length: u32,
    pub wave_data_offset: u32,
    pub wave_data_length: u32,
    pub items: Vec<BrsarGroupItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brsar {
    pub version: u32,
    pub sounds: Vec<BrsarSound>,
    pub files: Vec<BrsarFile>,
    pub groups: Vec<BrsarGroup>,
    pub strings: Vec<String>,
}

/// The bytes of one file of the archive: its header (RWSD/RSEQ/RBNK) and its sample data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrsarFileData {
    pub header: Vec<u8>,
    pub wave_data: Vec<u8>,
    pub group_id: usize,
}

pub fn is_brsar(buf: &[u8]) -> bool {
    buf.len() >= 0x28 && buf[0] == 0x52 && buf[1] == 0x53 && buf[2] == 0x41 && buf[3] == 0x52
}

fn check(cond: bool, msg: &str) -> Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Error::new(format!("BRSAR: {msg}")))
    }
}

struct Ref {
    data_type: u32,
    offset: i64,
    is_offset: u32,
}

pub fn parse_brsar(buf: &[u8]) -> Result<Brsar> {
    check(is_brsar(buf), "not an RSAR file")?;
    check(read_u16be(buf, 4)? == 0xfeff, "not big-endian")?;
    let version = read_u16be(buf, 6)? as u32;
    let symb_offset = read_u32be(buf, 0x10)? as i64;
    let info_offset = read_u32be(buf, 0x18)? as i64;
    let len = buf.len() as i64;
    check(info_offset > 0 && info_offset + 0x38 <= len, "INFO block out of range")?;
    check(latin1_slice(buf, info_offset, info_offset + 4) == "INFO", "missing INFO block")?;

    // SYMB: string table (offsets relative to the block + 8).
    let mut strings: Vec<String> = Vec::new();
    if symb_offset > 0 && latin1_slice(buf, symb_offset, symb_offset + 4) == "SYMB" {
        let base = symb_offset + 8;
        let table = base + read_u32be(buf, base)? as i64;
        let count = read_u32be(buf, table)? as i64;
        check(table + 4 + count * 4 <= len, "SYMB string table out of range")?;
        for i in 0..count {
            strings.push(c_string(buf, base + read_u32be(buf, table + 4 + i * 4)? as i64));
        }
    }
    let str_of = |id: i32| -> Option<String> {
        if id >= 0 && (id as usize) < strings.len() {
            Some(strings[id as usize].clone())
        } else {
            None
        }
    };

    // INFO: "ruint" references are 8 bytes (u8 isOffset, u8 dataType, u16 pad, u32 offset), relative to INFO + 8.
    let base = info_offset + 8;
    // The two bytes are `undefined` past the end, but the offset read after them throws there.
    let reference = |off: i64| -> Result<Ref> {
        let offset = read_u32be(buf, off + 4)? as i64;
        Ok(Ref { data_type: buf[off as usize + 1] as u32, offset, is_offset: buf[off as usize] as u32 })
    };
    let at = |off: i64| -> Result<i64> { Ok(base + reference(off)?.offset) };
    // A RuintList: u32 count followed by references. Returns the absolute addresses of the entries.
    let list = |addr: i64| -> Result<Vec<i64>> {
        let n = read_u32be(buf, addr)? as i64;
        check(addr + 4 + n * 8 <= len, "INFO list out of range")?;
        let mut out = Vec::new();
        for i in 0..n {
            out.push(base + read_u32be(buf, addr + 4 + i * 8 + 4)? as i64);
        }
        Ok(out)
    };

    let mut sounds = Vec::new();
    for (id, e) in list(at(base)?)?.into_iter().enumerate() {
        let string_id = read_i32be(buf, e)?;
        let detail = reference(e + 0x18)?;
        let sound_type = buf[e as usize + 0x16] as u32;
        let index = if detail.offset != 0 || detail.is_offset != 0 { read_i32be(buf, base + detail.offset)? } else { -1 };
        sounds.push(BrsarSound {
            id,
            name: str_of(string_id).unwrap_or_else(|| format!("sound_{id}")),
            file_id: read_i32be(buf, e + 4)?,
            player_id: read_i32be(buf, e + 8)?,
            volume: buf[e as usize + 0x14] as u32,
            sound_type: if sound_type != 0 { sound_type } else { detail.data_type },
            index,
        });
    }

    let mut files = Vec::new();
    for (id, e) in list(at(base + 0x18)?)?.into_iter().enumerate() {
        let ext = reference(e + 0x0c)?;
        let pos = reference(e + 0x14)?;
        let mut positions = Vec::new();
        if pos.offset != 0 || pos.is_offset != 0 {
            for p in list(base + pos.offset)? {
                positions.push(BrsarFilePosition { group_id: read_i32be(buf, p)?, index: read_i32be(buf, p + 4)? });
            }
        }
        files.push(BrsarFile {
            id,
            header_length: read_u32be(buf, e)?,
            data_length: read_u32be(buf, e + 4)?,
            external_name: if ext.offset != 0 { Some(c_string(buf, base + ext.offset)) } else { None },
            positions,
        });
    }

    let mut groups = Vec::new();
    for (id, e) in list(at(base + 0x20)?)?.into_iter().enumerate() {
        let items_ref = reference(e + 0x20)?;
        let name = str_of(read_i32be(buf, e)?);
        let header_offset = read_u32be(buf, e + 0x10)?;
        let header_length = read_u32be(buf, e + 0x14)?;
        let wave_data_offset = read_u32be(buf, e + 0x18)?;
        let wave_data_length = read_u32be(buf, e + 0x1c)?;
        let mut items = Vec::new();
        if items_ref.offset != 0 || items_ref.is_offset != 0 {
            for i in list(base + items_ref.offset)? {
                items.push(BrsarGroupItem {
                    file_id: read_i32be(buf, i)?,
                    header_offset: read_u32be(buf, i + 4)?,
                    header_length: read_u32be(buf, i + 8)?,
                    data_offset: read_u32be(buf, i + 0x0c)?,
                    data_length: read_u32be(buf, i + 0x10)?,
                });
            }
        }
        groups.push(BrsarGroup { id, name, header_offset, header_length, wave_data_offset, wave_data_length, items });
    }

    Ok(Brsar { version, sounds, files, groups, strings })
}

/// `findSound(brsar, nameOrId)` with a string: a sound's name, or its number in digits.
pub fn find_sound<'a>(brsar: &'a Brsar, name_or_id: &str) -> Option<&'a BrsarSound> {
    if !name_or_id.is_empty() && name_or_id.bytes().all(|b| b.is_ascii_digit()) {
        return name_or_id.parse::<usize>().ok().and_then(|id| brsar.sounds.get(id));
    }
    brsar.sounds.iter().find(|s| s.name == name_or_id)
}

/// `findSound(brsar, nameOrId)` with a number.
pub fn find_sound_by_id(brsar: &Brsar, id: usize) -> Option<&BrsarSound> {
    brsar.sounds.get(id)
}

/// The groups that store a file, in the archive's order.
pub fn file_groups(brsar: &Brsar, file_id: i32) -> Vec<&BrsarGroup> {
    let Some(file) = usize::try_from(file_id).ok().and_then(|i| brsar.files.get(i)) else {
        return Vec::new();
    };
    file.positions
        .iter()
        .filter_map(|p| usize::try_from(p.group_id).ok().and_then(|g| brsar.groups.get(g)))
        .collect()
}

/// Reads a file's header and sample data out of the archive (from the first group that holds it).
pub fn read_brsar_file(buf: &[u8], brsar: &Brsar, file_id: i32) -> Result<Option<BrsarFileData>> {
    let Some(file) = usize::try_from(file_id).ok().and_then(|i| brsar.files.get(i)) else {
        return Ok(None);
    };
    for pos in &file.positions {
        let group = usize::try_from(pos.group_id).ok().and_then(|g| brsar.groups.get(g));
        let item = group.and_then(|g| usize::try_from(pos.index).ok().and_then(|i| g.items.get(i)));
        let (Some(group), Some(item)) = (group, item) else {
            continue;
        };
        if item.file_id != file_id {
            continue;
        }
        let h = group.header_offset as usize + item.header_offset as usize;
        let d = group.wave_data_offset as usize + item.data_offset as usize;
        if h + item.header_length as usize > buf.len() || d + item.data_length as usize > buf.len() {
            return Err(Error::new(format!("BRSAR: file {file_id} in group {} is out of range", group.id)));
        }
        return Ok(Some(BrsarFileData {
            header: buf[h..h + item.header_length as usize].to_vec(),
            wave_data: buf[d..d + item.data_length as usize].to_vec(),
            group_id: group.id,
        }));
    }
    Ok(None)
}

// ---------------------------------------------------------------------------------------------------------------
// Builder, for synthetic test fixtures.

#[derive(Debug, Clone, Default)]
pub struct BuildBrsarSound {
    pub name: String,
    pub file_id: i32,
    /// Entry index in the RWSD.
    pub index: i32,
    pub sound_type: Option<u32>,
    pub volume: Option<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct BuildBrsarFile {
    pub file_id: i32,
    pub header: Vec<u8>,
    pub wave_data: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct BuildBrsarGroup {
    pub name: String,
    pub files: Vec<BuildBrsarFile>,
}

struct Placed {
    group_id: usize,
    index: usize,
    item: BrsarGroupItem,
}

struct Info {
    chunks: Vec<Vec<u8>>,
    pos: usize,
}

impl Info {
    fn append(&mut self, b: Vec<u8>) -> usize {
        let off = self.pos;
        self.pos += b.len();
        self.chunks.push(b);
        off
    }

    fn append_list(&mut self, entries: &[usize]) -> usize {
        let mut b = vec![0u8; 4 + entries.len() * 8];
        put_u32be(&mut b, entries.len() as u32, 0);
        for (i, e) in entries.iter().enumerate() {
            ref_buf(&mut b, 4 + i * 8, 0, *e);
        }
        self.append(b)
    }
}

fn ref_buf(b: &mut [u8], at: usize, data_type: u32, offset: usize) {
    b[at] = 1;
    b[at + 1] = data_type as u8;
    put_u32be(b, offset as u32, at + 4);
}

/// Builds a minimal RSAR: one SYMB string table (no search tries), INFO with sounds, files and groups, and a FILE
/// block holding each group's headers followed by its wave data. Every file must be in exactly one group.
pub fn build_brsar(sounds: &[BuildBrsarSound], groups: &[BuildBrsarGroup]) -> Vec<u8> {
    let names: Vec<&str> = sounds.iter().map(|s| s.name.as_str()).chain(groups.iter().map(|g| g.name.as_str())).collect();

    // SYMB
    let mut str_off = Vec::new();
    let mut str_data: Vec<Vec<u8>> = Vec::new();
    let mut str_pos = 0x14 + 4 + names.len() * 4;
    for n in &names {
        str_off.push(str_pos);
        let mut b = latin1_bytes(n);
        b.push(0);
        str_pos += b.len();
        str_data.push(b);
    }
    let mut symb_body = vec![0u8; align(8 + str_pos, 0x20) - 8];
    put_u32be(&mut symb_body, 0x14, 0);
    put_u32be(&mut symb_body, names.len() as u32, 0x14);
    for (i, o) in str_off.iter().enumerate() {
        put_u32be(&mut symb_body, *o as u32, 0x18 + i * 4);
    }
    let mut p = 0x18 + names.len() * 4;
    for b in &str_data {
        copy_into(&mut symb_body, b, p);
        p += b.len();
    }
    let mut symb = b"SYMB\0\0\0\0".to_vec();
    symb.extend_from_slice(&symb_body);
    let symb_len = symb.len() as u32;
    put_u32be(&mut symb, symb_len, 4);

    // FILE block layout
    let file_count =
        (groups.iter().flat_map(|g| g.files.iter().map(|f| f.file_id)).fold(-1, i32::max) + 1) as usize;
    let mut placed: Vec<Option<Placed>> = (0..file_count).map(|_| None).collect();
    // headerOffset, headerLength, dataOffset, dataLength
    let mut group_layout: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut file_chunks: Vec<u8> = Vec::new();
    let mut file_pos = 0x20usize; // relative to the FILE block
    for (gi, g) in groups.iter().enumerate() {
        let header_start = file_pos;
        for (index, f) in g.files.iter().enumerate() {
            let h_len = align(f.header.len(), 0x20);
            file_chunks.extend_from_slice(&f.header);
            file_chunks.resize(file_chunks.len() + h_len - f.header.len(), 0);
            placed[f.file_id as usize] = Some(Placed {
                group_id: gi,
                index,
                item: BrsarGroupItem {
                    file_id: f.file_id,
                    header_offset: (file_pos - header_start) as u32,
                    header_length: h_len as u32,
                    data_offset: 0,
                    data_length: 0,
                },
            });
            file_pos += h_len;
        }
        let data_start = file_pos;
        for f in &g.files {
            let d_len = align(f.wave_data.len(), 0x20);
            file_chunks.extend_from_slice(&f.wave_data);
            file_chunks.resize(file_chunks.len() + d_len - f.wave_data.len(), 0);
            let item = &mut placed[f.file_id as usize].as_mut().expect("placed above").item;
            item.data_offset = (file_pos - data_start) as u32;
            item.data_length = d_len as u32;
            file_pos += d_len;
        }
        group_layout.push((header_start, data_start - header_start, data_start, file_pos - data_start));
    }

    // INFO (offsets relative to INFO + 8). Laid out as: collection (6 refs), then tables and entries appended.
    let mut info = Info { chunks: Vec::new(), pos: 0x30 };

    let sound_entries: Vec<usize> = sounds
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut detail = vec![0u8; 0x10];
            put_i32be(&mut detail, s.index, 0);
            let detail_off = info.append(detail);
            let mut e = vec![0u8; 0x2c];
            put_i32be(&mut e, i as i32, 0);
            put_i32be(&mut e, s.file_id, 4);
            e[0x14] = s.volume.unwrap_or(0x7f);
            e[0x16] = s.sound_type.unwrap_or(sound_type::WAVE) as u8;
            ref_buf(&mut e, 0x18, s.sound_type.unwrap_or(sound_type::WAVE), detail_off);
            info.append(e)
        })
        .collect();
    let file_entries: Vec<usize> = (0..file_count)
        .map(|id| {
            let pl = placed[id].as_ref();
            let mut pos_entries = Vec::new();
            if let Some(pl) = pl {
                let mut pe = vec![0u8; 8];
                put_i32be(&mut pe, pl.group_id as i32, 0);
                put_i32be(&mut pe, pl.index as i32, 4);
                pos_entries.push(info.append(pe));
            }
            let pos_list = info.append_list(&pos_entries);
            let mut e = vec![0u8; 0x1c];
            put_u32be(&mut e, pl.map(|p| p.item.header_length).unwrap_or(0), 0);
            put_u32be(&mut e, pl.map(|p| p.item.data_length).unwrap_or(0), 4);
            put_i32be(&mut e, -1, 8);
            ref_buf(&mut e, 0x14, 0, pos_list);
            info.append(e)
        })
        .collect();
    // Group entries need absolute offsets, filled in once the INFO size is known.
    let group_entries: Vec<(usize, usize)> = groups
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            let items: Vec<usize> = g
                .files
                .iter()
                .map(|f| {
                    let it = &placed[f.file_id as usize].as_ref().expect("placed above").item;
                    let mut b = vec![0u8; 0x18];
                    put_i32be(&mut b, it.file_id, 0);
                    put_u32be(&mut b, it.header_offset, 4);
                    put_u32be(&mut b, it.header_length, 8);
                    put_u32be(&mut b, it.data_offset, 0x0c);
                    put_u32be(&mut b, it.data_length, 0x10);
                    info.append(b)
                })
                .collect();
            let item_list = info.append_list(&items);
            let mut e = vec![0u8; 0x28];
            put_i32be(&mut e, (sounds.len() + gi) as i32, 0);
            put_i32be(&mut e, -1, 4);
            ref_buf(&mut e, 0x20, 0, item_list);
            let chunk = info.chunks.len();
            (info.append(e), chunk)
        })
        .collect();
    let sound_list = info.append_list(&sound_entries);
    let bank_list = info.append_list(&[]);
    let player_list = info.append_list(&[]);
    let file_list = info.append_list(&file_entries);
    let group_list = info.append_list(&group_entries.iter().map(|g| g.0).collect::<Vec<_>>());
    let footer = info.append(vec![0u8; 0x14]);
    let mut collection = vec![0u8; 0x30];
    for (i, o) in [sound_list, bank_list, player_list, file_list, group_list, footer].into_iter().enumerate() {
        ref_buf(&mut collection, i * 8, 0, o);
    }

    let info_len = align(8 + info.pos, 0x20);
    let symb_offset = 0x40;
    let info_offset = symb_offset + symb.len();
    let file_offset = info_offset + info_len;
    for (gi, (_, chunk)) in group_entries.iter().enumerate() {
        let (header_offset, header_length, data_offset, data_length) = group_layout[gi];
        let e = &mut info.chunks[*chunk];
        put_u32be(e, (file_offset + header_offset) as u32, 0x10);
        put_u32be(e, header_length as u32, 0x14);
        put_u32be(e, (file_offset + data_offset) as u32, 0x18);
        put_u32be(e, data_length as u32, 0x1c);
    }
    let mut info_block = vec![0u8; info_len];
    write_latin1(&mut info_block, "INFO", 0);
    put_u32be(&mut info_block, info_len as u32, 4);
    copy_into(&mut info_block, &collection, 8);
    let mut q = 8 + 0x30;
    for c in &info.chunks {
        copy_into(&mut info_block, c, q);
        q += c.len();
    }

    let mut file_block = vec![0u8; 0x20];
    file_block.extend_from_slice(&file_chunks);
    write_latin1(&mut file_block, "FILE", 0);
    let file_block_len = file_block.len() as u32;
    put_u32be(&mut file_block, file_block_len, 4);

    let mut header = vec![0u8; 0x40];
    write_latin1(&mut header, "RSAR", 0);
    put_u16be(&mut header, 0xfeff, 4);
    put_u16be(&mut header, 0x0104, 6);
    put_u32be(&mut header, file_offset as u32 + file_block_len, 8);
    put_u16be(&mut header, 0x40, 0x0c);
    put_u16be(&mut header, 3, 0x0e);
    put_u32be(&mut header, symb_offset as u32, 0x10);
    put_u32be(&mut header, symb.len() as u32, 0x14);
    put_u32be(&mut header, info_offset as u32, 0x18);
    put_u32be(&mut header, info_len as u32, 0x1c);
    put_u32be(&mut header, file_offset as u32, 0x20);
    put_u32be(&mut header, file_block_len, 0x24);
    header.extend_from_slice(&symb);
    header.extend_from_slice(&info_block);
    header.extend_from_slice(&file_block);
    header
}
