//! NW4R BRRES resource archives, plus TEX0 (texture) and PLT0 (palette) sub-files.
//!
//! Layout ported from BrawlLib (BrawlCrate, GPL-3.0): BrawlLib/SSBB/Types/BRES.cs, TEX0.cs, PLT0.cs,
//! BrawlLib/SSBB/ResourceNodes/BRESNode.cs, Graphics/TEX0Node.cs, Graphics/PLT0Node.cs.
//! https://github.com/soopercool101/BrawlCrate
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::IndexMap;

use super::gx::{decode_gx, decode_palette, gx_format_name_or_fmt, gx_image_size, is_paletted};
use crate::js::{
    align, c_string, copy_into, latin1_slice, put_i32be, put_u16be, put_u32be, read_i32be, read_u16be, read_u32be,
    subarray, subarray_from, utf16_len, write_latin1, Error, Result,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrresFile {
    /// Folder name, e.g. "Textures(NW4R)", "Palettes(NW4R)", "3DModels(NW4R)".
    pub folder: String,
    pub name: String,
    /// 4-char tag of the sub-file, e.g. "TEX0", "PLT0", "MDL0".
    pub tag: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brres {
    pub files: Vec<BrresFile>,
}

pub fn is_brres(buf: &[u8]) -> bool {
    buf.len() >= 0x10 && buf[0] == 0x62 && buf[1] == 0x72 && buf[2] == 0x65 && buf[3] == 0x73
}

fn read_name(buf: &[u8], off: i64) -> String {
    if off <= 0 || off >= buf.len() as i64 {
        return String::new();
    }
    c_string(buf, off)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupEntry {
    pub name: String,
    pub data_offset: i64,
}

/// Reads an NW4R resource index group (skipping its reference/root entry). Offsets are made absolute.
pub fn read_resource_group(buf: &[u8], group_off: i64) -> Result<Vec<GroupEntry>> {
    let count = read_i32be(buf, group_off + 4)? as i64;
    let mut out = Vec::new();
    for i in 1..=count {
        let e = group_off + 8 + i * 16;
        let name_off = read_i32be(buf, e + 8)? as i64;
        let data_off = read_i32be(buf, e + 12)? as i64;
        out.push(GroupEntry { name: read_name(buf, group_off + name_off), data_offset: group_off + data_off });
    }
    Ok(out)
}

/// Where the pixels of the TEX0 at `at` end, from its start. Textures may share pixels that come after the last of
/// their headers, and the game reads them there whatever size the texture's own section says it has.
fn tex0_pixels_end(buf: &[u8], at: i64) -> Option<i64> {
    let data = read_i32be(buf, at + 0x10).ok()? as i64;
    let (width, height) = (read_u16be(buf, at + 0x1c).ok()?, read_u16be(buf, at + 0x1e).ok()?);
    let pixels = gx_image_size(read_u32be(buf, at + 0x20).ok()?, width as usize, height as usize).ok()?;
    (data > 0).then_some(data + pixels as i64)
}

pub fn parse_brres(buf: &[u8]) -> Result<Brres> {
    if !is_brres(buf) {
        return Err(Error::new("Not a BRRES file"));
    }
    let root_off = read_u16be(buf, 0x0c)? as i64;
    if latin1_slice(buf, root_off, root_off + 4) != "root" {
        return Err(Error::new("BRRES: missing root section"));
    }
    let mut files = Vec::new();
    for folder in read_resource_group(buf, root_off + 8)? {
        for f in read_resource_group(buf, folder.data_offset)? {
            let tag = latin1_slice(buf, f.data_offset, f.data_offset + 4);
            let mut size = read_u32be(buf, f.data_offset + 4)? as i64;
            if tag == "TEX0" {
                size = size.max(tex0_pixels_end(buf, f.data_offset).unwrap_or(0));
            }
            files.push(BrresFile {
                folder: folder.name.clone(),
                name: f.name,
                tag,
                data: subarray(buf, f.data_offset, (buf.len() as i64).min(f.data_offset + size)).to_vec(),
            });
        }
    }
    Ok(Brres { files })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tex0Info {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub format_name: String,
    pub mip_count: i32,
    pub has_palette: bool,
    /// Raw pixel data of mip level 0.
    pub pixels: Vec<u8>,
}

pub fn parse_tex0(tex: &[u8], fallback_name: &str) -> Result<Tex0Info> {
    if latin1_slice(tex, 0, 4) != "TEX0" {
        return Err(Error::new("Not a TEX0"));
    }
    let data_off = read_i32be(tex, 0x10)? as i64;
    let name_off = read_i32be(tex, 0x14)? as i64;
    let has_palette = read_i32be(tex, 0x18)? != 0;
    let width = read_u16be(tex, 0x1c)? as u32;
    let height = read_u16be(tex, 0x1e)? as u32;
    let format = read_u32be(tex, 0x20)?;
    let mip_count = read_i32be(tex, 0x24)?;
    let mut name = fallback_name.to_string();
    if name_off > 0 && name_off < tex.len() as i64 {
        let n = read_name(tex, name_off);
        if !n.is_empty() {
            name = n;
        }
    }
    Ok(Tex0Info {
        name,
        width,
        height,
        format,
        format_name: gx_format_name_or_fmt(format),
        mip_count,
        has_palette: has_palette || is_paletted(format),
        pixels: subarray_from(tex, data_off).to_vec(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plt0Info {
    pub name: String,
    pub format: u32,
    pub count: u32,
    pub data: Vec<u8>,
}

pub fn parse_plt0(plt: &[u8], fallback_name: &str) -> Result<Plt0Info> {
    if latin1_slice(plt, 0, 4) != "PLT0" {
        return Err(Error::new("Not a PLT0"));
    }
    let data_off = read_i32be(plt, 0x10)? as i64;
    let name_off = read_i32be(plt, 0x14)? as i64;
    let format = read_u32be(plt, 0x18)?;
    let count = read_u16be(plt, 0x1c)? as u32;
    let mut name = fallback_name.to_string();
    if name_off > 0 && name_off < plt.len() as i64 {
        let n = read_name(plt, name_off);
        if !n.is_empty() {
            name = n;
        }
    }
    Ok(Plt0Info { name, format, count, data: subarray(plt, data_off, data_off + count as i64 * 2).to_vec() })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes a TEX0 (mip 0) to RGBA8, using the given palette for colour-indexed formats.
pub fn decode_tex0(tex: &Tex0Info, palette: Option<&Plt0Info>) -> Result<DecodedImage> {
    let mut pal: Option<Vec<u8>> = None;
    if is_paletted(tex.format) {
        let Some(palette) = palette else {
            return Err(Error::new(format!("TEX0 {}: palette required for {}", tex.name, tex.format_name)));
        };
        pal = Some(decode_palette(&palette.data, palette.format, palette.count as usize)?);
    }
    Ok(DecodedImage {
        width: tex.width,
        height: tex.height,
        rgba: decode_gx(tex.format, &tex.pixels, tex.width as usize, tex.height as usize, pal.as_deref())?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrresTexture {
    pub tex: Tex0Info,
    pub palette: Option<Plt0Info>,
}

/// Lists every TEX0 of a BRRES, paired with its same-named PLT0 when the format is colour-indexed.
pub fn list_brres_textures(brres: &Brres) -> Result<Vec<BrresTexture>> {
    let mut palettes: IndexMap<&str, Plt0Info> = IndexMap::new();
    for f in &brres.files {
        if f.tag == "PLT0" {
            palettes.insert(&f.name, parse_plt0(&f.data, &f.name)?);
        }
    }
    let mut out = Vec::new();
    for f in &brres.files {
        if f.tag != "TEX0" {
            continue;
        }
        let mut tex = parse_tex0(&f.data, &f.name)?;
        tex.name = f.name.clone(); // the group name is authoritative
        let palette = if is_paletted(tex.format) { palettes.get(f.name.as_str()).cloned() } else { None };
        out.push(BrresTexture { tex, palette });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------
// Builder used by tests to create synthetic BRRES files (TEX0 / PLT0 only).

fn build_group(count: usize, data_offsets_from_group: &[i64], name_offsets_from_group: &[i64]) -> Vec<u8> {
    let mut g = vec![0u8; 8 + (count + 1) * 16];
    let len = g.len() as i32;
    put_i32be(&mut g, len, 0);
    put_i32be(&mut g, count as i32, 4);
    put_u16be(&mut g, 0xffff, 8); // reference entry
    for i in 0..count {
        let e = 8 + (i + 1) * 16;
        put_u16be(&mut g, 0, e);
        put_i32be(&mut g, name_offsets_from_group[i] as i32, e + 8);
        put_i32be(&mut g, data_offsets_from_group[i] as i32, e + 12);
    }
    g
}

pub fn build_tex0(format: u32, width: u16, height: u16, pixels: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 0x40];
    write_latin1(&mut h, "TEX0", 0);
    put_i32be(&mut h, 0x40 + pixels.len() as i32, 4);
    put_i32be(&mut h, 3, 8);
    put_i32be(&mut h, 0x40, 0x10);
    put_i32be(&mut h, 0, 0x14);
    put_i32be(&mut h, if is_paletted(format) { 1 } else { 0 }, 0x18);
    put_u16be(&mut h, width, 0x1c);
    put_u16be(&mut h, height, 0x1e);
    put_u32be(&mut h, format, 0x20);
    put_i32be(&mut h, 1, 0x24);
    h.extend_from_slice(pixels);
    h
}

pub fn build_plt0(format: u32, entries: &[u16]) -> Vec<u8> {
    let mut h = vec![0u8; 0x40];
    write_latin1(&mut h, "PLT0", 0);
    let mut data = vec![0u8; align(entries.len() * 2, 32)];
    for (i, v) in entries.iter().enumerate() {
        put_u16be(&mut data, *v, i * 2);
    }
    put_i32be(&mut h, 0x40 + data.len() as i32, 4);
    put_i32be(&mut h, 1, 8);
    put_i32be(&mut h, 0x40, 0x10);
    put_u32be(&mut h, format, 0x18);
    put_u16be(&mut h, entries.len() as u16, 0x1c);
    h.extend_from_slice(&data);
    h
}

/// Builds a BRRES with a "Textures(NW4R)" folder and optionally "Palettes(NW4R)". Each item is a name and its
/// TEX0 / PLT0 file.
pub fn build_brres(textures: &[(&str, Vec<u8>)], palettes: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut folders: Vec<(&str, &[(&str, Vec<u8>)])> = vec![("Textures(NW4R)", textures)];
    if !palettes.is_empty() {
        folders.push(("Palettes(NW4R)", palettes));
    }
    // Layout: header(0x10) | root tag+size(8) | root group | folder groups | sub-files | string table
    let root_off = 0x10usize;
    let root_group_off = root_off + 8;
    let root_group_size = 8 + (folders.len() + 1) * 16;
    let mut folder_group_offs = Vec::new();
    let mut cur = root_group_off + root_group_size;
    for (_, items) in &folders {
        folder_group_offs.push(cur);
        cur += 8 + (items.len() + 1) * 16;
    }
    cur = align(cur, 0x20);
    let mut file_offs: Vec<Vec<usize>> = Vec::new();
    for (_, items) in &folders {
        let mut offs = Vec::new();
        for (_, data) in items.iter() {
            offs.push(cur);
            cur = align(cur + data.len(), 0x20);
        }
        file_offs.push(offs);
    }
    // String table: [u32 len][chars\0] padded to 4
    let mut strings: Vec<Vec<u8>> = Vec::new();
    let mut str_off: IndexMap<String, usize> = IndexMap::new();
    let mut add_str = |s: &str| {
        if str_off.contains_key(s) {
            return;
        }
        let len = utf16_len(s);
        let mut b = vec![0u8; align(4 + len + 1, 4)];
        put_u32be(&mut b, len as u32, 0);
        write_latin1(&mut b, s, 4);
        let off = cur + strings.iter().map(|x| x.len()).sum::<usize>() + 4;
        strings.push(b);
        str_off.insert(s.to_string(), off);
    };
    for (name, items) in &folders {
        add_str(name);
        for (item, _) in items.iter() {
            add_str(item);
        }
    }
    let total = cur + strings.iter().map(|x| x.len()).sum::<usize>();
    let mut out = vec![0u8; total];
    write_latin1(&mut out, "bres", 0);
    put_u16be(&mut out, 0xfeff, 4);
    put_u32be(&mut out, total as u32, 8);
    put_u16be(&mut out, root_off as u16, 0x0c);
    put_u16be(&mut out, (1 + folders.iter().map(|f| f.1.len()).sum::<usize>()) as u16, 0x0e);
    write_latin1(&mut out, "root", root_off);
    put_i32be(&mut out, (root_group_size + 8 + folder_group_offs.len()) as i32, root_off + 4);
    let rel = |a: usize, b: usize| a as i64 - b as i64;
    let root_group = build_group(
        folders.len(),
        &folder_group_offs.iter().map(|o| rel(*o, root_group_off)).collect::<Vec<_>>(),
        &folders.iter().map(|f| rel(str_off[f.0], root_group_off)).collect::<Vec<_>>(),
    );
    copy_into(&mut out, &root_group, root_group_off);
    for (fi, (_, items)) in folders.iter().enumerate() {
        let go = folder_group_offs[fi];
        let group = build_group(
            items.len(),
            &file_offs[fi].iter().map(|o| rel(*o, go)).collect::<Vec<_>>(),
            &items.iter().map(|it| rel(str_off[it.0], go)).collect::<Vec<_>>(),
        );
        copy_into(&mut out, &group, go);
        for (ii, (name, data)) in items.iter().enumerate() {
            let o = file_offs[fi][ii];
            copy_into(&mut out, data, o);
            put_i32be(&mut out, -(o as i32), o + 0x0c);
            put_i32be(&mut out, rel(str_off[*name], o) as i32, o + 0x14);
        }
    }
    let mut so = cur;
    for s in &strings {
        copy_into(&mut out, s, so);
        so += s.len();
    }
    out
}
