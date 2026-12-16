//! Sound group replacements (".sawnd", from the Sawndz tool) that Project+ loads from the SD card instead of a BRSAR
//! group: /Project+/pf/sfx/<group index as 3 hex digits>.sawnd, e.g. 000.sawnd for group 0 (snd_group_joucyu, the
//! resident common sounds). The game keeps the disc BRSAR's INFO (sound names -> file + entry index) and takes the
//! group's file headers and wave data from the .sawnd.
//!
//! Layout (big-endian), established from the P+ SD card and cross-checked against the disc BRSAR's groups:
//!   u8  version (2)
//!   u32 group id (the BRSAR group index + 7)
//!   u32 wave data length
//!   per file of the group (the BRSAR group's item count): u32 file id, u32 wave data offset, u32 wave data length
//!   the files' headers back to back (RWSD/RSEQ/RBNK; each one's length is in its NW4R header at +8)
//!   the wave data (the last `wave data length` bytes)
//
// SPDX-License-Identifier: GPL-3.0-or-later

use super::brsar::{BrsarFileData, BrsarGroup};
use crate::js::{put_u32be, read_u32be, Error, Result};

pub const SAWND_GROUP_ID_BIAS: u32 = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SawndFile {
    pub file_id: u32,
    pub header: Vec<u8>,
    pub wave_data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sawnd {
    pub version: u32,
    pub group_id: u32,
    pub files: Vec<SawndFile>,
}

/// SD path (relative to the P+ root) of the replacement for a BRSAR group.
pub fn sawnd_path(group_index: usize) -> String {
    format!("sfx/{group_index:03X}.sawnd")
}

fn check(cond: bool, msg: impl FnOnce() -> String) -> Result<()> {
    if cond {
        Ok(())
    } else {
        Err(Error::new(format!("sawnd: {}", msg())))
    }
}

fn is_nw4r_magic(buf: &[u8], at: usize) -> bool {
    at + 4 <= buf.len() && matches!(&buf[at..at + 4], b"RWSD" | b"RSEQ" | b"RBNK" | b"RWAR" | b"RWAV")
}

/// Parses a .sawnd for a BRSAR group. The file count is not stored in the file, so it comes from the group (and the
/// file ids must match the group's, in order). Of the group, its `id` and its items' `file_id` are used.
pub fn parse_sawnd(buf: &[u8], group: &BrsarGroup) -> Result<Sawnd> {
    check(buf.len() >= 9, || "too short".into())?;
    let version = buf[0] as u32;
    check(version == 2, || format!("unsupported version {version}"))?;
    let group_id = read_u32be(buf, 1)?;
    let wave_len = read_u32be(buf, 5)? as usize;
    let n = group.items.len();
    check(9 + n * 12 <= buf.len(), || "file table out of range".into())?;
    check(wave_len <= buf.len(), || "wave data length out of range".into())?;
    let wave_start = buf.len() - wave_len;
    let mut files = Vec::new();
    let mut h = 9 + n * 12;
    for i in 0..n {
        let e = (9 + i * 12) as i64;
        let file_id = read_u32be(buf, e)?;
        let data_offset = read_u32be(buf, e + 4)? as usize;
        let data_length = read_u32be(buf, e + 8)? as usize;
        check(file_id as i64 == group.items[i].file_id as i64, || {
            format!("file {i} is {file_id}, group {} has {}", group.id, group.items[i].file_id)
        })?;
        check(h + 0x10 <= wave_start, || format!("header of file {file_id} out of range"))?;
        let header_length = read_u32be(buf, h as i64 + 8)? as usize;
        check(h + header_length <= wave_start, || format!("header of file {file_id} out of range"))?;
        check(data_offset + data_length <= wave_len, || format!("wave data of file {file_id} out of range"))?;
        files.push(SawndFile {
            file_id,
            header: buf[h..h + header_length].to_vec(),
            wave_data: buf[wave_start + data_offset..wave_start + data_offset + data_length].to_vec(),
        });
        h += header_length;
        // Headers may be padded beyond their NW4R length (P+'s 000.sawnd has 32 bytes after its RWSD): skip to the next
        // header's magic.
        if i + 1 < n {
            let mut pad = 0;
            while pad <= 0x100 && h + pad + 4 <= wave_start && !is_nw4r_magic(buf, h + pad) {
                pad += 4;
            }
            check(is_nw4r_magic(buf, h + pad), || format!("no header for file {}", group.items[i + 1].file_id))?;
            h += pad;
        }
    }
    Ok(Sawnd { version, group_id, files })
}

/// A file's header and wave data from a parsed .sawnd, in the shape read_brsar_file returns.
pub fn sawnd_file(sawnd: &Sawnd, group_index: usize, file_id: i32) -> Option<BrsarFileData> {
    let f = sawnd.files.iter().find(|x| x.file_id as i64 == file_id as i64)?;
    Some(BrsarFileData { header: f.header.clone(), wave_data: f.wave_data.clone(), group_id: group_index })
}

/// Builds a .sawnd (for synthetic test fixtures) from each file's id, header and wave data.
pub fn build_sawnd(group_index: u32, files: &[(u32, &[u8], &[u8])]) -> Vec<u8> {
    let mut table = vec![0u8; 9 + files.len() * 12];
    table[0] = 2;
    put_u32be(&mut table, group_index + SAWND_GROUP_ID_BIAS, 1);
    let mut pos = 0usize;
    for (i, (file_id, _, wave_data)) in files.iter().enumerate() {
        put_u32be(&mut table, *file_id, 9 + i * 12);
        put_u32be(&mut table, pos as u32, 13 + i * 12);
        put_u32be(&mut table, wave_data.len() as u32, 17 + i * 12);
        pos += wave_data.len();
    }
    put_u32be(&mut table, pos as u32, 5);
    for (_, header, _) in files {
        table.extend_from_slice(header);
    }
    for (_, _, wave_data) in files {
        table.extend_from_slice(wave_data);
    }
    table
}
