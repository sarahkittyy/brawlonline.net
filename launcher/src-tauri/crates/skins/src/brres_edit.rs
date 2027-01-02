//! Textures added to a BRRES the game reads (docs/design/skins-library.md §3): the CSS portraits
//! (`MenSelchrFaceB<CharNo>0.brres`), stock icons (`StockFaceTex.brres`) and battle portraits of the
//! extra CSS slots.
//!
//! P+'s portrait files share pixel data between textures (one pose, a palette per costume), so the
//! file is not rebuilt from its parts: its body (every sub-file and the string table) is kept byte
//! for byte and moved down as one block, the index groups in front of it are written again, and
//! the new textures go after it. A copy of a texture is a new TEX0 (and PLT0) header pointing back
//! at the original's pixels and colours: 0x40 bytes each.
//!
//! The game finds a texture by name through the group's Patricia tree (NW4R ResDic), so the groups
//! get real trees ([`dict_tree`], as wszst's lib-brres.c `calc_brres_entry` builds them).

use crate::extra_slots::Image;
use crate::texture_encode::{encode, scaled};
use ppo_brawl_assets::formats::brres::parse_tex0;
use ppo_brawl_assets::formats::gx::{decode_gx, gx_format, gx_image_size, is_paletted, palette_format};
use ppo_brawl_assets::js::{put_i32be, put_u16be, put_u32be, read_i32be, read_u16be, read_u32be};
use std::collections::BTreeMap;

/// A texture to add: its name and where its pixels come from.
pub struct NewTexture {
    pub name: String,
    pub source: TextureSource,
}

pub enum TextureSource {
    /// The texture (and its palette, if any) of that name in the same file.
    CopyOf(String),
    /// Encoded pixels: GX format, size, data (no palette).
    Pixels {
        format: u32,
        width: u16,
        height: u16,
        data: Vec<u8>,
    },
    /// 8-bit colour indices (GX C8, 8x4 tiles) and their RGB5A3 palette: P+'s portraits' own form,
    /// half the bytes of RGB5A3 (the game reads some of these files into buffers no larger than
    /// its own files need).
    Indexed {
        width: u16,
        height: u16,
        indices: Vec<u8>,
        palette: Vec<u16>,
    },
}

/// One entry of an NW4R index group, for the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictNode {
    pub id: u16,
    pub left: u16,
    pub right: u16,
}

fn highest_bit(mut v: u8) -> u16 {
    let mut i = 7u16;
    while i > 0 && v & 0x80 == 0 {
        i -= 1;
        v <<= 1;
    }
    i
}

fn calc_id(object: Option<&[u8]>, subject: &[u8]) -> u16 {
    match object {
        Some(o) if o.len() >= subject.len() => {
            for i in (0..subject.len()).rev() {
                let ch = o[i] ^ subject[i];
                if ch != 0 {
                    return ((i as u16) << 3) | highest_bit(ch);
                }
            }
            0xFFFF
        }
        _ => match subject.len() {
            0 => 0xFFFF,
            n => (((n - 1) as u16) << 3) | highest_bit(subject[n - 1]),
        },
    }
}

fn id_bit(name: &[u8], id: u16) -> bool {
    let at = (id >> 3) as usize;
    at < name.len() && (name[at] >> (id & 7)) & 1 != 0
}

/// The Patricia tree of an index group whose entries are `names` (in that order): entry 0 is the
/// root (no name), entry i + 1 is `names[i]`.
pub fn dict_tree(names: &[&[u8]]) -> Vec<DictNode> {
    let mut nodes = vec![DictNode {
        id: 0xFFFF,
        left: 0,
        right: 0,
    }];
    let name_of = |i: usize| -> &[u8] {
        if i == 0 {
            &[]
        } else {
            names[i - 1]
        }
    };
    for idx in 1..=names.len() {
        let name = name_of(idx);
        let mut entry = DictNode {
            id: calc_id(None, name),
            left: idx as u16,
            right: idx as u16,
        };
        let mut prev = 0usize;
        let mut current = nodes[0].left as usize;
        let mut is_right = false;
        while entry.id <= nodes[current].id && nodes[current].id < nodes[prev].id {
            if entry.id == nodes[current].id {
                let cur_name = name_of(current);
                entry.id = calc_id(Some(cur_name), name);
                if id_bit(cur_name, entry.id) {
                    entry.left = idx as u16;
                    entry.right = current as u16;
                } else {
                    entry.left = current as u16;
                    entry.right = idx as u16;
                }
            }
            prev = current;
            is_right = id_bit(name, nodes[current].id);
            current = if is_right {
                nodes[current].right
            } else {
                nodes[current].left
            } as usize;
        }
        let cur_name = name_of(current);
        if cur_name.len() == name.len() && id_bit(cur_name, entry.id) {
            entry.right = current as u16;
        } else {
            entry.left = current as u16;
        }
        if is_right {
            nodes[prev].right = idx as u16;
        } else {
            nodes[prev].left = idx as u16;
        }
        nodes.push(entry);
    }
    nodes
}

fn err(what: &str) -> String {
    format!("The game file is not one the launcher can add to: {what}")
}

fn rd32(buf: &[u8], at: usize) -> Result<i32, String> {
    read_i32be(buf, at as i64).map_err(|e| e.to_string())
}

fn name_at(buf: &[u8], at: usize) -> Result<Vec<u8>, String> {
    let end = buf
        .get(at..)
        .and_then(|b| b.iter().position(|&c| c == 0))
        .ok_or_else(|| err("a name"))?;
    Ok(buf[at..at + end].to_vec())
}

/// An index group as read: (name, absolute sub-file offset) per entry.
/// A BRRES index group: each entry's name and where its data is.
pub(crate) type Group = Vec<(Vec<u8>, usize)>;

/// A texture for `new_brres`: its name, TEX0 and PLT0 (for C8). (In the game's files a palette can be alone.)
pub(crate) type NewSub = (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>);

pub(crate) fn read_group(buf: &[u8], at: usize) -> Result<Group, String> {
    let count = rd32(buf, at + 4)?;
    if !(0..=100_000).contains(&count) {
        return Err(err("a group"));
    }
    let mut out = Vec::new();
    for i in 1..=count as usize {
        let e = at + 8 + i * 16;
        let name = rd32(buf, e + 8)?;
        let data = rd32(buf, e + 12)?;
        let name_abs = (at as i64 + name as i64) as usize;
        let data_abs = (at as i64 + data as i64) as usize;
        if data_abs >= buf.len() || name_abs >= buf.len() {
            return Err(err("an entry"));
        }
        out.push((name_at(buf, name_abs)?, data_abs));
    }
    Ok(out)
}

pub(crate) fn group_size(count: usize) -> usize {
    8 + (count + 1) * 16
}

/// Writes an index group at `at` of `out`: entries (name position, data position), both absolute.
pub(crate) fn write_group(out: &mut [u8], at: usize, entries: &[(Vec<u8>, usize, usize)]) {
    let names: Vec<&[u8]> = entries.iter().map(|e| e.0.as_slice()).collect();
    let tree = dict_tree(&names);
    put_u32be(out, group_size(entries.len()) as u32, at);
    put_u32be(out, entries.len() as u32, at + 4);
    for (i, node) in tree.iter().enumerate() {
        let e = at + 8 + i * 16;
        put_u16be(out, node.id, e);
        put_u16be(out, 0, e + 2);
        put_u16be(out, node.left, e + 4);
        put_u16be(out, node.right, e + 6);
        if i == 0 {
            put_i32be(out, 0, e + 8);
            put_i32be(out, 0, e + 12);
        } else {
            let (_, name, data) = &entries[i - 1];
            put_i32be(out, *name as i32 - at as i32, e + 8);
            put_i32be(out, *data as i32 - at as i32, e + 12);
        }
    }
}

const TEXTURES: &[u8] = b"Textures(NW4R)";
const PALETTES: &[u8] = b"Palettes(NW4R)";
const MODELS: &[u8] = b"3DModels(NW4R)";

/// `brres` with `adds` added to its textures (a name it already has is replaced).
pub fn add_textures(brres: &[u8], adds: &[NewTexture]) -> Result<Vec<u8>, String> {
    if brres.len() < 0x10 || &brres[..4] != b"bres" || read_u16be(brres, 4).ok() != Some(0xFEFF) {
        return Err(err("not a BRRES"));
    }
    let root = read_u16be(brres, 0x0C).map_err(|e| e.to_string())? as usize;
    if brres.get(root..root + 4) != Some(b"root") {
        return Err(err("no root"));
    }
    let folders = read_group(brres, root + 8)?;
    let mut groups: Vec<(Vec<u8>, Group)> = Vec::new();
    for (name, at) in &folders {
        groups.push((name.clone(), read_group(brres, *at)?));
    }
    // The body: from the first sub-file to the end (the sub-files and the string table).
    let body_start = groups
        .iter()
        .flat_map(|g| g.1.iter().map(|e| e.1))
        .min()
        .ok_or_else(|| err("no files"))?;
    let groups_end = folders.iter().map(|(_, at)| *at).max().unwrap_or(root + 8);
    if body_start < groups_end {
        return Err(err("its files are among its groups"));
    }
    let snapshot = groups.clone();
    let tex_of = |name: &str| -> Option<usize> {
        snapshot
            .iter()
            .find(|g| g.0 == TEXTURES)?
            .1
            .iter()
            .find(|e| e.0 == name.as_bytes())
            .map(|e| e.1)
    };
    let pal_of = |name: &str| -> Option<usize> {
        snapshot
            .iter()
            .find(|g| g.0 == PALETTES)?
            .1
            .iter()
            .find(|e| e.0 == name.as_bytes())
            .map(|e| e.1)
    };
    for g in [TEXTURES, PALETTES] {
        if !groups.iter().any(|x| x.0 == g) {
            groups.push((g.to_vec(), Vec::new()));
        }
    }

    // The new sub-files (relative to the end of the moved body) and their names.
    struct Added {
        tex: Vec<u8>,
        pal: Option<Vec<u8>>,
        name: Vec<u8>,
        // For a copy: the original's TEX0 / PLT0 (absolute in `brres`), whose data offsets are rebased.
        copy_of: Option<(usize, Option<usize>)>,
    }
    let mut added: Vec<Added> = Vec::new();
    for add in adds {
        match &add.source {
            TextureSource::CopyOf(from) => {
                let t = tex_of(from).ok_or_else(|| err(&format!("no texture {from}")))?;
                if brres.get(t..t + 4) != Some(b"TEX0") {
                    return Err(err("a texture is not a TEX0"));
                }
                let tex = brres[t..t + 0x40].to_vec();
                let paletted = rd32(brres, t + 0x18)? != 0;
                let pal = if paletted {
                    let p = pal_of(from).ok_or_else(|| err(&format!("no palette {from}")))?;
                    Some((p, brres[p..p + 0x40].to_vec()))
                } else {
                    None
                };
                added.push(Added {
                    tex,
                    pal: pal.as_ref().map(|p| p.1.clone()),
                    name: add.name.as_bytes().to_vec(),
                    copy_of: Some((t, pal.map(|p| p.0))),
                });
            }
            TextureSource::Pixels {
                format,
                width,
                height,
                data,
            } => {
                let tex =
                    ppo_brawl_assets::formats::brres::build_tex0(*format, *width, *height, data);
                added.push(Added {
                    tex,
                    pal: None,
                    name: add.name.as_bytes().to_vec(),
                    copy_of: None,
                });
            }
            TextureSource::Indexed {
                width,
                height,
                indices,
                palette,
            } => {
                let tex = ppo_brawl_assets::formats::brres::build_tex0(
                    gx_format::C8,
                    *width,
                    *height,
                    indices,
                );
                let pal =
                    ppo_brawl_assets::formats::brres::build_plt0(palette_format::RGB5A3, palette);
                added.push(Added {
                    tex,
                    pal: Some(pal),
                    name: add.name.as_bytes().to_vec(),
                    copy_of: None,
                });
            }
        }
    }
    let replaced: Vec<Vec<u8>> = added.iter().map(|a| a.name.clone()).collect();
    for g in groups.iter_mut() {
        if g.0 == TEXTURES || g.0 == PALETTES {
            g.1.retain(|e| !replaced.contains(&e.0));
        }
    }

    // Layout: header 0x10 | root (8) | root group | folder groups | (pad 0x20) body | added | names
    let root_at = 0x10usize;
    let root_group = root_at + 8;
    let mut at = root_group + group_size(groups.len());
    let mut folder_at = Vec::new();
    for g in &groups {
        folder_at.push(at);
        let new_here = match g.0.as_slice() {
            TEXTURES => added.len(),
            PALETTES => added.iter().filter(|a| a.pal.is_some()).count(),
            _ => 0,
        };
        at += group_size(g.1.len() + new_here);
    }
    let new_body = at.div_ceil(0x20) * 0x20;
    let delta = new_body as i64 - body_start as i64;
    let body = &brres[body_start..];
    let mut out = vec![0u8; new_body];
    out.extend_from_slice(body);
    out.resize(out.len().div_ceil(0x20) * 0x20, 0);
    // Each kept sub-file's offset back to the file's start (+0x0C) moves with it.
    for g in &groups {
        for (_, sub) in &g.1 {
            let new_at = (*sub as i64 + delta) as usize;
            put_i32be(&mut out, -(new_at as i32), new_at + 0x0C);
        }
    }
    // The added sub-files.
    let mut placed: Vec<(usize, Option<usize>)> = Vec::new();
    for a in &added {
        let t = out.len();
        out.extend_from_slice(&a.tex);
        out.resize(out.len().div_ceil(0x20) * 0x20, 0);
        let p = a.pal.as_ref().map(|pal| {
            let p = out.len();
            out.extend_from_slice(pal);
            out.resize(out.len().div_ceil(0x20) * 0x20, 0);
            p
        });
        put_i32be(&mut out, -(t as i32), t + 0x0C);
        if let Some((orig_t, orig_p)) = a.copy_of {
            // Point at the original's pixels (and colours), moved by `delta`.
            let data = orig_t as i64 + rd32(brres, orig_t + 0x10)? as i64 + delta;
            put_i32be(&mut out, (data - t as i64) as i32, t + 0x10);
            if let (Some(p), Some(op)) = (p, orig_p) {
                let data = op as i64 + rd32(brres, op + 0x10)? as i64 + delta;
                put_i32be(&mut out, (data - p as i64) as i32, p + 0x10);
            }
        }
        if let Some(p) = p {
            put_i32be(&mut out, -(p as i32), p + 0x0C);
        }
        placed.push((t, p));
    }
    // Names of the added sub-files: [u32 length][bytes]\0, padded to 4.
    let mut new_names: Vec<usize> = Vec::new();
    for a in &added {
        out.resize(out.len().div_ceil(4) * 4, 0);
        let mut len = [0u8; 4];
        put_u32be(&mut len, a.name.len() as u32, 0);
        out.extend_from_slice(&len);
        new_names.push(out.len());
        out.extend_from_slice(&a.name);
        out.push(0);
    }
    out.resize(out.len().div_ceil(4) * 4, 0);
    for (i, (t, p)) in placed.iter().enumerate() {
        put_i32be(&mut out, new_names[i] as i32 - *t as i32, t + 0x14);
        if let Some(p) = p {
            put_i32be(&mut out, new_names[i] as i32 - *p as i32, p + 0x14);
        }
    }
    // Folder names: kept from the old string table when it had them, else added.
    let find_name = |out: &[u8], name: &[u8]| -> Option<usize> {
        let n = name.len();
        (4..out.len().saturating_sub(n)).find(|&p| {
            out[p..p + n] == *name
                && out[p + n] == 0
                && read_u32be(out, (p - 4) as i64).ok() == Some(n as u32)
        })
    };
    let mut folder_names = Vec::new();
    for g in &groups {
        let at = match find_name(&out, &g.0) {
            Some(at) => at,
            None => {
                out.resize(out.len().div_ceil(4) * 4, 0);
                let mut len = [0u8; 4];
                put_u32be(&mut len, g.0.len() as u32, 0);
                out.extend_from_slice(&len);
                let at = out.len();
                out.extend_from_slice(&g.0);
                out.push(0);
                at
            }
        };
        folder_names.push(at);
    }
    out.resize(out.len().div_ceil(4) * 4, 0);

    // The groups.
    let mut root_entries = Vec::new();
    let mut sub_count = 0usize;
    for (fi, g) in groups.iter().enumerate() {
        let mut entries: Vec<(Vec<u8>, usize, usize)> = Vec::new();
        for (name, sub) in &g.1 {
            let new_at = (*sub as i64 + delta) as usize;
            let name_at = (new_at as i64 + rd32(&out, new_at + 0x14)? as i64) as usize;
            if out.get(name_at..name_at + name.len()) != Some(name.as_slice()) {
                // A sub-file whose own name offset is not its entry's name: find the entry's in the
                // string table instead.
                let found = find_name(&out, name).ok_or_else(|| err("a name is missing"))?;
                entries.push((name.clone(), found, new_at));
            } else {
                entries.push((name.clone(), name_at, new_at));
            }
        }
        for (i, a) in added.iter().enumerate() {
            match g.0.as_slice() {
                TEXTURES => entries.push((a.name.clone(), new_names[i], placed[i].0)),
                PALETTES => {
                    if let Some(p) = placed[i].1 {
                        entries.push((a.name.clone(), new_names[i], p));
                    }
                }
                _ => {}
            }
        }
        sub_count += entries.len();
        write_group(&mut out, folder_at[fi], &entries);
        root_entries.push((g.0.clone(), folder_names[fi], folder_at[fi]));
    }
    write_group(&mut out, root_group, &root_entries);
    out[..4].copy_from_slice(b"bres");
    put_u16be(&mut out, 0xFEFF, 4);
    put_u16be(&mut out, read_u16be(brres, 6).unwrap_or(0), 6);
    let total = out.len() as u32;
    put_u32be(&mut out, total, 8);
    put_u16be(&mut out, root_at as u16, 0x0C);
    put_u16be(&mut out, (1 + sub_count) as u16, 0x0E);
    out[root_at..root_at + 4].copy_from_slice(b"root");
    put_u32be(
        &mut out,
        (folder_at.last().copied().unwrap_or(root_group) - root_at) as u32 + 8,
        root_at + 4,
    );
    Ok(out)
}

/// A BRRES of textures alone (a battle portrait file): `(name, source)` with Indexed or Pixels
/// sources. Smallest form: nothing but the groups, the sub-files and their names.
pub fn new_brres(textures: &[NewTexture]) -> Result<Vec<u8>, String> {
    // A one-texture seed, then every texture added over it and the seed's left out: add_textures
    // keeps a body, so the seed is built here as the body itself would be.
    let mut subs: Vec<NewSub> = Vec::new();
    for t in textures {
        match &t.source {
            TextureSource::Indexed {
                width,
                height,
                indices,
                palette,
            } => subs.push((
                t.name.as_bytes().to_vec(),
                Some(ppo_brawl_assets::formats::brres::build_tex0(
                    gx_format::C8,
                    *width,
                    *height,
                    indices,
                )),
                Some(ppo_brawl_assets::formats::brres::build_plt0(
                    palette_format::RGB5A3,
                    palette,
                )),
            )),
            TextureSource::Pixels {
                format,
                width,
                height,
                data,
            } => subs.push((
                t.name.as_bytes().to_vec(),
                Some(ppo_brawl_assets::formats::brres::build_tex0(*format, *width, *height, data)),
                None,
            )),
            TextureSource::CopyOf(_) => return Err(err("a copy in a new file")),
        }
    }
    Ok(of_subs(&subs))
}

/// The textures and palettes of a BRRES of nothing else, by name. `None`: it can't be taken apart (some share their
/// pixels).
pub(crate) fn apart(brres: &[u8]) -> Option<Vec<NewSub>> {
    if !brres.starts_with(b"bres") {
        return None;
    }
    let sub = |at: usize, tag: &[u8]| {
        let size = usize::try_from(rd32(brres, at + 4).ok()?).ok()?;
        let data = usize::try_from(rd32(brres, at + 0x10).ok()?).ok()?;
        let sub = brres.get(at..at.checked_add(size)?)?;
        (sub.starts_with(tag) && (0x40..=size).contains(&data)).then(|| sub.to_vec())
    };
    let mut out: Vec<NewSub> = Vec::new();
    let mut palettes = Vec::new();
    for (folder, at) in read_group(brres, usize::from(read_u16be(brres, 0x0C).ok()?) + 8).ok()? {
        for (name, at) in read_group(brres, at).ok()? {
            match folder.as_slice() {
                TEXTURES => out.push((name, Some(sub(at, b"TEX0")?), None)),
                PALETTES => palettes.push((name, sub(at, b"PLT0")?)),
                _ => return None,
            }
        }
    }
    for (name, palette) in palettes {
        match out.iter_mut().find(|(n, _, own)| *n == name && own.is_none()) {
            Some(with) => with.2 = Some(palette),
            None => out.push((name, None, Some(palette))),
        }
    }
    Some(out)
}

/// The textures (and palettes) of `brres` that [`only`] can take out of it, with at most how many bytes each is there.
pub fn sizes(brres: &[u8]) -> Option<Vec<(String, usize)>> {
    let size = |(name, tex, pal): NewSub| {
        let bytes: usize = [tex, pal].into_iter().flatten().map(|b| b.len().next_multiple_of(0x20)).sum();
        (String::from_utf8_lossy(&name).into_owned(), bytes + 2 * 16 + name.len() + 8)
    };
    Some(apart(brres)?.into_iter().map(size).collect())
}

/// How often a texture may be halved, and how small a side of it may get.
const HALVED: usize = 2;
const SMALLEST: u32 = 32;

/// The sub-file `tex` at half its width and height: its own next level where it has more of them, otherwise made from the
/// first. None for a palette's (an average of two colours is none of it), and one that is small or no power of two.
fn halved(tex: &[u8]) -> Option<Vec<u8>> {
    let (from, size) = half_of(tex)?;
    let t = parse_tex0(tex, "").ok()?;
    let mut out = tex[..0x40].to_vec();
    if t.mip_count > 1 {
        out.extend_from_slice(tex.get(0x40 + from..0x40 + from + size)?);
    } else {
        let mut rgba = decode_gx(t.format, &t.pixels, t.width as usize, t.height as usize, None).ok()?;
        if matches!(t.format, gx_format::I4 | gx_format::I8) {
            // (Read as see-through where they are dark.)
            rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        }
        let img = Image { width: t.width, height: t.height, rgba };
        out.extend(encode(t.format, &scaled(&img, t.width / 2, t.height / 2))?);
    }
    put_u16be(&mut out, (t.width / 2) as u16, 0x1C);
    put_u16be(&mut out, (t.height / 2) as u16, 0x1E);
    let levels = (t.mip_count - 1).max(1);
    put_i32be(&mut out, levels, 0x24);
    put_u32be(&mut out, ((levels - 1) as f32).to_bits(), 0x2C);
    let size = out.len() as i32;
    put_i32be(&mut out, size, 4);
    Some(out)
}

/// By a texture's head: how long its first level is, and all that is left of it at half its size ([`halved`]).
fn half_of(tex: &[u8]) -> Option<(usize, usize)> {
    let (w, h) = (u32::from(read_u16be(tex, 0x1C).ok()?), u32::from(read_u16be(tex, 0x1E).ok()?));
    let (format, levels) = (read_u32be(tex, 0x20).ok()?, rd32(tex, 0x24).ok()?);
    if !tex.starts_with(b"TEX0") || rd32(tex, 0x10).ok()? != 0x40 || is_paletted(format) || rd32(tex, 0x18).ok()? != 0 {
        return None;
    }
    if !w.is_power_of_two() || !h.is_power_of_two() || w.min(h) < 2 * SMALLEST || !(0..=11).contains(&levels) {
        return None;
    }
    let level = |n: i32| gx_image_size(format, (w >> n).max(1) as usize, (h >> n).max(1) as usize).ok();
    let left = (1..levels.max(2)).map(level).sum::<Option<usize>>()?;
    let first = level(0)?;
    let there = tex.len() - 0x40;
    (there >= first && (levels < 2 || there >= first + left)).then_some((first, left))
}

/// The textures of `brres` that [`with_halved`] can make smaller, each with its size as it is, halved once, twice.
pub fn halves(brres: &[u8]) -> Vec<(String, Vec<usize>)> {
    let sizes = |tex: &[u8]| {
        let mut head = tex.to_vec();
        let mut out = vec![tex.len()];
        while let Some((_, left)) = half_of(&head).filter(|_| out.len() <= HALVED) {
            out.push(0x40 + left);
            let (w, h, levels) = (read_u16be(&head, 0x1C).ok()?, read_u16be(&head, 0x1E).ok()?, rd32(&head, 0x24).ok()?);
            put_u16be(&mut head, w / 2, 0x1C);
            put_u16be(&mut head, h / 2, 0x1E);
            put_i32be(&mut head, (levels - 1).max(1), 0x24);
            head.truncate(0x40 + left);
        }
        Some(out).filter(|o| o.len() > 1)
    };
    let one = |(name, tex, _): NewSub| Some((String::from_utf8(name).ok()?, sizes(&tex?)?));
    apart(brres).unwrap_or_default().into_iter().filter_map(one).collect()
}

/// `brres` with each texture in `times` halved that often.
pub fn with_halved(brres: &[u8], times: &BTreeMap<String, usize>) -> Option<Vec<u8>> {
    let mut subs = apart(brres)?;
    for (name, tex, _) in &mut subs {
        for _ in 0..times.get(&*String::from_utf8_lossy(name)).copied().unwrap_or(0) {
            *tex = Some(halved(tex.as_ref()?)?);
        }
    }
    Some(of_subs(&subs))
}

/// What a BRRES of textures takes besides them, at most.
pub const AROUND: usize = 0x100;

/// `brres` with only the textures and palettes that `is_kept`.
pub fn only(brres: &[u8], is_kept: impl Fn(&str) -> bool) -> Option<Vec<u8>> {
    let mut subs = apart(brres)?;
    subs.retain(|(name, ..)| is_kept(&String::from_utf8_lossy(name)));
    Some(of_subs(&subs))
}

/// The textures and palettes of a BRRES that has nothing but models and those: where each file is, and what its name
/// becomes. None when it has other files too, or has them mixed: only what lies behind the last model and before the names
/// can be made shorter.
fn own_textures(brres: &[u8]) -> Option<BTreeMap<usize, Vec<u8>>> {
    if !brres.starts_with(b"bres") {
        return None;
    }
    let (mut out, mut models, mut behind) = (BTreeMap::new(), 0, 0);
    for (folder, at) in read_group(brres, usize::from(read_u16be(brres, 0x0C).ok()?) + 8).ok()? {
        for (_, file) in read_group(brres, at).ok()? {
            let end = file.checked_add(usize::try_from(rd32(brres, file + 4).ok()?).ok()?)?;
            let bytes = brres.get(file..end).filter(|b| b.len() >= 0x40);
            match folder.as_slice() {
                MODELS => models = models.max(end),
                PALETTES => _ = out.insert(file, bytes?.to_vec()),
                TEXTURES => _ = out.insert(file, smallest(bytes?)?),
                _ => return None,
            }
            behind = behind.max(end);
        }
    }
    let first = *out.keys().next()?;
    (models <= first && first % 0x20 == 0 && behind <= brres.len()).then_some(out)
}

/// A texture of the same name and format that is one block large.
fn smallest(tex: &[u8]) -> Option<Vec<u8>> {
    let data = 0x40;
    if !tex.starts_with(b"TEX0") || rd32(tex, 0x10).ok()? != data as i32 {
        return None;
    }
    let block = if rd32(tex, 0x20).ok()? == gx_format::RGBA8 as i32 { 0x40 } else { 0x20 };
    let mut out = tex.get(..data + block)?.to_vec();
    out[data..].fill(0);
    put_i32be(&mut out, (data + block) as i32, 4);
    put_u16be(&mut out, 4, 0x1C);
    put_u16be(&mut out, 4, 0x1E);
    put_i32be(&mut out, 1, 0x24);
    // (How far its smaller sizes go, and where its maker had it.)
    out[0x28..data].fill(0);
    Some(out)
}

/// How many bytes [`small_textures`] saves of `brres`.
pub fn textures_take(brres: &[u8]) -> usize {
    small_textures(brres).map_or(0, |out| brres.len() - out.len())
}

/// `brres` with its textures as small as they can be, for models that aren't seen. None when that saves nothing, or
/// something in it isn't known. Each stays by its name: Smashville's code looks for the villagers' eyes and mouths (`e.0`,
/// `m.0`), and draws other random numbers without them.
pub fn small_textures(brres: &[u8]) -> Option<Vec<u8>> {
    let files = own_textures(brres)?;
    let from = *files.keys().next()?;
    let to = files.keys().map(|at| Some(at + usize::try_from(rd32(brres, at + 4).ok()?).ok()?)).max()?? / 0x20 * 0x20;
    let mut small: Vec<u8> = Vec::new();
    let mut now: BTreeMap<usize, usize> = BTreeMap::new();
    for (at, file) in &files {
        now.insert(*at, from + small.len());
        small.extend(file);
        small.resize(small.len().next_multiple_of(0x20), 0);
    }
    let cut = to.checked_sub(from + small.len()).filter(|cut| *cut > 0)?;
    let word = |at: usize| rd32(brres, at).ok();
    let offset = |base: usize, at: usize| base.checked_add_signed(word(at)? as isize);
    // Every place that says where a name is, with where that is counted from.
    let mut named: Vec<(usize, usize)> = Vec::new();
    let list = |at: usize, named: &mut Vec<(usize, usize)>| -> Option<Vec<usize>> {
        let items = read_group(brres, at).ok()?;
        named.extend((1..=items.len()).map(|n| (at, at + 8 + n * 16 + 8)));
        Some(items.into_iter().map(|(_, item)| item).collect())
    };
    let root = usize::from(read_u16be(brres, 0x0C).ok()?) + 8;
    let folders = read_group(brres, root).ok()?;
    let (_, models) = folders.iter().find(|(name, _)| name == MODELS)?;
    for model in list(*models, &mut named)? {
        // (Two more lists, for furs, since version 10.)
        let furs = if word(model + 8)? >= 10 { 2 } else { 0 };
        named.push((model, model + 0x3C + furs * 6));
        for n in 0..11 + furs {
            if word(model + 0x10 + n * 4)? == 0 {
                continue;
            }
            for item in list(offset(model, model + 0x10 + n * 4)?, &mut named)? {
                match n {
                    // The lists of commands, and the shaders, have no names in them.
                    0 => {}
                    1 => named.push((item, item + 8)),
                    _ if n < 6 + furs => named.push((item, item + 0x0C)),
                    _ if n == 6 + furs => {
                        named.push((item, item + 8));
                        let count = usize::try_from(word(item + 0x2C)?).ok().filter(|n| *n <= 8)?;
                        let first = if count > 0 { offset(item, item + 0x30)? } else { 0 };
                        for used in (0..count).map(|n| first + n * 0x34) {
                            named.extend((0..2).filter(|k| word(used + k * 4).is_some_and(|v| v != 0)).map(|k| (used, used + k * 4)));
                        }
                    }
                    _ if n == 8 + furs => named.push((item, item + 0x38)),
                    _ => {}
                }
            }
        }
    }
    for folder in folders.iter().filter(|(name, _)| name != MODELS) {
        for file in list(folder.1, &mut named)? {
            named.push((file, file + 0x14));
        }
    }
    named.extend((1..=folders.len()).map(|n| (root, root + 8 + n * 16 + 8)));
    let mut out = [&brres[..from], &small, &brres[to..]].concat();
    for (base, at) in named {
        // (Each is a name, behind the textures: where it isn't, this isn't the file it is taken for.)
        let name = offset(base, at)?;
        name_at(brres, name).ok().filter(|n| name >= to && rd32(brres, name - 4).ok() == i32::try_from(n.len()).ok())?;
        let moved = now.get(&base).copied().or((at + 4 <= from).then_some(base))?;
        put_i32be(&mut out, (name - cut) as i32 - moved as i32, moved + (at - base));
    }
    for (_, group) in folders.iter().filter(|(name, _)| name != MODELS) {
        for (n, (_, file)) in read_group(brres, *group).ok()?.iter().enumerate() {
            put_i32be(&mut out, now[file] as i32 - *group as i32, group + 8 + (n + 1) * 16 + 12);
        }
    }
    for at in now.values() {
        put_i32be(&mut out, -(*at as i32), at + 0x0C);
    }
    let size = out.len() as u32;
    put_u32be(&mut out, size, 8);
    Some(out)
}

pub(crate) fn of_subs(subs: &[NewSub]) -> Vec<u8> {
    let with_tex = subs.iter().filter(|s| s.1.is_some()).count();
    let with_pal = subs.iter().filter(|s| s.2.is_some()).count();
    let folders: Vec<&[u8]> = if with_pal > 0 {
        vec![TEXTURES, PALETTES]
    } else {
        vec![TEXTURES]
    };
    let root_group = 0x18usize;
    let tex_group = root_group + group_size(folders.len());
    let pal_group = tex_group + group_size(with_tex);
    let start = (pal_group
        + if with_pal > 0 {
            group_size(with_pal)
        } else {
            0
        })
    .div_ceil(0x20)
        * 0x20;
    let mut out = vec![0u8; start];
    let mut placed = Vec::new();
    for (_, tex, pal) in subs {
        placed.push([tex, pal].map(|file| {
            file.as_ref().map(|file| {
                let at = out.len();
                out.extend_from_slice(file);
                out.resize(out.len().div_ceil(0x20) * 0x20, 0);
                at
            })
        }));
    }
    let name_at = |out: &mut Vec<u8>, name: &[u8]| -> usize {
        out.resize(out.len().div_ceil(4) * 4, 0);
        out.extend_from_slice(&(name.len() as u32).to_be_bytes());
        let at = out.len();
        out.extend_from_slice(name);
        out.push(0);
        at
    };
    let folder_names: Vec<usize> = folders.iter().map(|f| name_at(&mut out, f)).collect();
    let sub_names: Vec<usize> = subs.iter().map(|s| name_at(&mut out, &s.0)).collect();
    out.resize(out.len().div_ceil(4) * 4, 0);
    let mut tex_entries = Vec::new();
    let mut pal_entries = Vec::new();
    for (i, files) in placed.iter().enumerate() {
        for (at, entries) in files.iter().zip([&mut tex_entries, &mut pal_entries]) {
            if let Some(at) = at {
                put_i32be(&mut out, -(*at as i32), at + 0x0C);
                put_i32be(&mut out, sub_names[i] as i32 - *at as i32, at + 0x14);
                entries.push((subs[i].0.clone(), sub_names[i], *at));
            }
        }
    }
    write_group(&mut out, tex_group, &tex_entries);
    let mut roots = vec![(TEXTURES.to_vec(), folder_names[0], tex_group)];
    if with_pal > 0 {
        write_group(&mut out, pal_group, &pal_entries);
        roots.push((PALETTES.to_vec(), folder_names[1], pal_group));
    }
    write_group(&mut out, root_group, &roots);
    out[..4].copy_from_slice(b"bres");
    put_u16be(&mut out, 0xFEFF, 4);
    let total = out.len() as u32;
    put_u32be(&mut out, total, 8);
    put_u16be(&mut out, 0x10, 0x0C);
    put_u16be(
        &mut out,
        (1 + tex_entries.len() + pal_entries.len()) as u16,
        0x0E,
    );
    out[0x10..0x14].copy_from_slice(b"root");
    put_u32be(
        &mut out,
        (if with_pal > 0 {
            pal_group + group_size(with_pal)
        } else {
            tex_group + group_size(with_tex)
        } - 0x10) as u32,
        0x14,
    );
    out
}

fn to_rgb5a3(c: [u8; 4]) -> u16 {
    if c[3] >= 0xE0 {
        0x8000 | (u16::from(c[0] >> 3) << 10) | (u16::from(c[1] >> 3) << 5) | u16::from(c[2] >> 3)
    } else {
        (u16::from(c[3] >> 5) << 12)
            | (u16::from(c[0] >> 4) << 8)
            | (u16::from(c[1] >> 4) << 4)
            | u16::from(c[2] >> 4)
    }
}

/// At most `most` colours for these pixels (median cut).
pub fn palette_of(px: &[[u8; 4]], most: usize) -> Vec<[u8; 4]> {
    // Boxes of pixel colours, split on their widest channel until there are as many.
    let mut boxes: Vec<Vec<[u8; 4]>> = vec![px.to_vec()];
    while boxes.len() < most {
        let (i, ch, range) = boxes
            .iter()
            .enumerate()
            .map(|(i, b)| {
                (0..4)
                    .map(|c| {
                        let (lo, hi) = b
                            .iter()
                            .fold((255u8, 0u8), |(lo, hi), p| (lo.min(p[c]), hi.max(p[c])));
                        (i, c, hi.saturating_sub(lo))
                    })
                    .max_by_key(|x| x.2)
                    .unwrap_or((i, 0, 0))
            })
            .max_by_key(|x| x.2)
            .unwrap_or((0, 0, 0));
        if range == 0 {
            break;
        }
        let mut b = std::mem::take(&mut boxes[i]);
        b.sort_unstable_by_key(|p| p[ch]);
        let upper = b.split_off(b.len() / 2);
        boxes[i] = b;
        boxes.push(upper);
    }
    boxes
        .iter()
        .filter(|b| !b.is_empty())
        .map(|b| {
            let mut sum = [0u64; 4];
            for p in b {
                for c in 0..4 {
                    sum[c] += u64::from(p[c]);
                }
            }
            sum.map(|s| (s / b.len() as u64) as u8)
        })
        .collect()
}

/// RGBA8 as GX C8 with an RGB5A3 palette of at most 256 colours.
pub fn encode_indexed(width: usize, height: usize, rgba: &[u8]) -> (Vec<u8>, Vec<u16>) {
    let px: Vec<[u8; 4]> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| [c[0], c[1], c[2], if c[3] < 16 { 0 } else { c[3] }])
        .collect();
    let palette_rgba = palette_of(&px, 256);
    let nearest = |p: &[u8; 4]| -> u8 {
        palette_rgba
            .iter()
            .enumerate()
            .min_by_key(|(_, q)| {
                (0..4)
                    .map(|c| (i32::from(p[c]) - i32::from(q[c])).pow(2) as u32)
                    .sum::<u32>()
            })
            .map(|(i, _)| i as u8)
            .unwrap_or(0)
    };
    let mut indices = Vec::with_capacity(width.div_ceil(8) * 8 * height.div_ceil(4) * 4);
    for ty in 0..height.div_ceil(4) {
        for tx in 0..width.div_ceil(8) {
            for y in 0..4 {
                for x in 0..8 {
                    let (px_x, px_y) = (tx * 8 + x, ty * 4 + y);
                    indices.push(if px_x < width && px_y < height {
                        nearest(&px[px_y * width + px_x])
                    } else {
                        0
                    });
                }
            }
        }
    }
    let mut palette: Vec<u16> = palette_rgba.iter().map(|&c| to_rgb5a3(c)).collect();
    palette.resize(256, 0);
    (indices, palette)
}

/// Encodes RGBA8 (row-major) as GX RGB5A3 (4x4 tiles).
pub fn encode_rgb5a3(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let tw = width.div_ceil(4);
    let th = height.div_ceil(4);
    let mut out = Vec::with_capacity(tw * th * 32);
    for ty in 0..th {
        for tx in 0..tw {
            for y in 0..4 {
                for x in 0..4 {
                    let (px, py) = (tx * 4 + x, ty * 4 + y);
                    let c = if px < width && py < height {
                        let i = (py * width + px) * 4;
                        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
                    } else {
                        [0, 0, 0, 0]
                    };
                    let v: u16 = if c[3] >= 0xE0 {
                        0x8000
                            | (u16::from(c[0] >> 3) << 10)
                            | (u16::from(c[1] >> 3) << 5)
                            | u16::from(c[2] >> 3)
                    } else {
                        (u16::from(c[3] >> 5) << 12)
                            | (u16::from(c[0] >> 4) << 8)
                            | (u16::from(c[1] >> 4) << 4)
                            | u16::from(c[2] >> 4)
                    };
                    out.extend_from_slice(&v.to_be_bytes());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_brawl_assets::formats::brres::{
        build_plt0, build_tex0, list_brres_textures, parse_brres,
    };
    use ppo_brawl_assets::formats::gx::gx_format;

    fn names(prefix: &str, from: u32, to: u32) -> Vec<Vec<u8>> {
        (from..=to)
            .map(|n| format!("{prefix}{n:03}").into_bytes())
            .collect()
    }

    #[test]
    fn tree_matches_the_games_files() {
        // P+ 3.2.1's MenSelchrFaceB000.brres, Textures(NW4R): (id, left, right) of the root and its
        // 18 entries MenSelchrFaceB.001..018, as BrawlBox wrote them.
        let n = names("MenSelchrFaceB.", 1, 18);
        let refs: Vec<&[u8]> = n.iter().map(|v| v.as_slice()).collect();
        let tree = dict_tree(&refs);
        let got: Vec<(u16, u16, u16)> = tree.iter().map(|d| (d.id, d.left, d.right)).collect();
        assert_eq!(got, EXPECTED_FACE_TREE.to_vec());
    }

    /// A model with a bone, points, a material that is drawn with `Skin`, and an object; then the textures, then all names.
    fn model_with_textures(textures: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0u8; 0x18];
        let mut names: Vec<(usize, usize, String)> = Vec::new();
        out[..4].copy_from_slice(b"bres");
        put_u16be(&mut out, 0x10, 0x0C);
        put_u16be(&mut out, 2 + textures.len() as u16, 0x0E);
        fn group(out: &mut Vec<u8>, names: &mut Vec<(usize, usize, String)>, items: &[&str]) -> usize {
            let at = out.len();
            out.resize(at + group_size(items.len()), 0);
            put_i32be(out, items.len() as i32, at + 4);
            names.extend(items.iter().enumerate().map(|(n, name)| (at, at + 8 + (n + 1) * 16 + 8, (*name).to_owned())));
            at
        }
        let points_at = |out: &mut Vec<u8>, group: usize, n: usize| {
            let here = (out.len() - group) as i32;
            put_i32be(out, here, group + 8 + (n + 1) * 16 + 12);
        };
        let root = group(&mut out, &mut names, &["3DModels(NW4R)", "Textures(NW4R)"]);
        points_at(&mut out, root, 0);
        let models = group(&mut out, &mut names, &["StgMan"]);
        points_at(&mut out, root, 1);
        let folder = group(&mut out, &mut names, &textures.iter().map(|t| t.0).collect::<Vec<_>>());
        out.resize(out.len().next_multiple_of(0x20), 0);
        points_at(&mut out, models, 0);
        let model = out.len();
        out.resize(model + 0x60, 0);
        out[model..model + 4].copy_from_slice(b"MDL0");
        put_i32be(&mut out, 11, model + 8);
        names.push((model, model + 0x48, "StgMan".into()));
        for (list, item, size, name_at) in [(1, "TopN", 0xD0, 8), (2, "points", 0x40, 0x0C), (8, "skin", 0x100, 8), (10, "polygon0", 0x68, 0x38), (11, "Skin", 0x10, usize::MAX)] {
            let here = (out.len() - model) as i32;
            put_i32be(&mut out, here, model + 0x10 + list * 4);
            let g = group(&mut out, &mut names, &[item]);
            points_at(&mut out, g, 0);
            let at = out.len();
            out.resize(at + size, 0);
            if name_at < size {
                names.push((at, at + name_at, item.into()));
            }
            if list == 8 {
                put_i32be(&mut out, 1, at + 0x2C);
                put_i32be(&mut out, 0x40, at + 0x30);
                names.push((at + 0x40, at + 0x40, "Skin".into()));
            }
        }
        out.resize(out.len().next_multiple_of(0x20), 0);
        let size = (out.len() - model) as i32;
        put_i32be(&mut out, size, model + 4);
        for (n, (name, tex)) in textures.iter().enumerate() {
            points_at(&mut out, folder, n);
            names.push((out.len(), out.len() + 0x14, (*name).to_owned()));
            out.extend_from_slice(tex);
            out.resize(out.len().next_multiple_of(0x20), 0);
        }
        for (base, at, name) in names {
            out.extend((name.len() as u32).to_be_bytes());
            let here = (out.len() - base) as i32;
            put_i32be(&mut out, here, at);
            out.extend(name.as_bytes());
            out.push(0);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        let size = out.len() as i32;
        put_i32be(&mut out, size, 8);
        out
    }

    #[test]
    fn a_model_that_is_not_seen_needs_only_small_textures() {
        let tex = |fill: u8| build_tex0(gx_format::C8, 32, 32, &vec![fill; 32 * 32]);
        let file = model_with_textures(&[("Skin", tex(1)), ("Eyes", tex(2))]);
        let out = small_textures(&file).unwrap();
        assert_eq!((textures_take(&file), rd32(&out, 8).unwrap() as usize), (file.len() - out.len(), out.len()));
        assert_eq!(file.len() - out.len(), 2 * (32 * 32 - 0x20));
        // All is as it was but for where the names are, and the code of a stage still finds each texture.
        let root = |b: &[u8]| read_group(b, 0x18).unwrap();
        assert_eq!(root(&out), root(&file));
        let left = read_group(&out, root(&out)[1].1).unwrap();
        assert_eq!(left.iter().map(|t| t.0.as_slice()).collect::<Vec<_>>(), [b"Skin", b"Eyes"]);
        for (name, at) in &left {
            assert_eq!((&out[*at..at + 4], rd32(&out, at + 4), rd32(&out, at + 0x20)), (&b"TEX0"[..], Ok(0x60), Ok(gx_format::C8 as i32)));
            assert_eq!((rd32(&out, at + 0x0C), read_u16be(&out, *at as i64 + 0x1C).ok()), (Ok(-(*at as i32)), Some(4)));
            assert_eq!(&name_at(&out, at + rd32(&out, at + 0x14).unwrap() as usize).unwrap(), name);
        }
        let model = read_group(&out, root(&out)[0].1).unwrap();
        assert_eq!(model, read_group(&file, root(&file)[0].1).unwrap());
        let at = model[0].1;
        let named = |b: &[u8], base: usize, by: usize| name_at(b, base + rd32(b, base + by).unwrap() as usize).unwrap();
        assert_eq!(named(&out, at, 0x48), b"StgMan");
        for (list, by) in [(1, 8), (2, 0x0C), (8, 8), (10, 0x38)] {
            let group = |b: &[u8]| read_group(b, at + rd32(b, at + 0x10 + list * 4).unwrap() as usize).unwrap();
            assert_eq!(group(&out), group(&file));
            let (name, item) = &group(&out)[0];
            assert_eq!(&named(&out, *item, by), name);
            if list == 8 {
                assert_eq!(named(&out, item + 0x40, 0), b"Skin");
            }
        }
        // Nothing to take out, or not in the order the game's own files have: left alone.
        assert_eq!((small_textures(&out), small_textures(&shared_file()), textures_take(b"no")), (None, None, 0));
        let mut other = file.clone();
        let man = other.windows(6).rposition(|w| w == b"StgMan").unwrap();
        put_i32be(&mut other, 9, man - 4);
        assert_eq!(small_textures(&other), None);
        // Cut short anywhere, it is refused or read, never a panic.
        for n in (0..file.len()).step_by(7) {
            let _ = small_textures(&file[..n]);
        }
    }

    const EXPECTED_FACE_TREE: [(u16, u16, u16); 19] = [
        (0xFFFF, 1, 0),
        (0x008D, 0, 8),
        (0x0089, 10, 3),
        (0x0088, 12, 13),
        (0x008A, 2, 6),
        (0x0088, 14, 15),
        (0x0089, 5, 7),
        (0x0088, 16, 17),
        (0x008B, 4, 9),
        (0x0088, 18, 9),
        (0x0088, 10, 11),
        (0x0080, 1, 11),
        (0x0080, 2, 12),
        (0x0080, 3, 13),
        (0x0080, 4, 14),
        (0x0080, 5, 15),
        (0x0080, 6, 16),
        (0x0080, 7, 17),
        (0x0080, 8, 18),
    ];

    /// A BRRES whose two textures share one pixel block (as P+'s portrait files do).
    fn shared_file() -> Vec<u8> {
        let pixels = vec![7u8; 8 * 4];
        let t1 = build_tex0(gx_format::C8, 8, 4, &pixels);
        let t2 = build_tex0(gx_format::C8, 8, 4, &pixels);
        let p1 = build_plt0(2, &[0x8000; 4]);
        let p2 = build_plt0(2, &[0xFFFF; 4]);
        ppo_brawl_assets::formats::brres::build_brres(
            &[("Face.001", t1), ("Face.002", t2)],
            &[("Face.001", p1), ("Face.002", p2)],
        )
    }

    /// What the game reads of a texture or palette: its sub-file (found through the tree) and the
    /// bytes its data offset points at.
    fn game_data(file: &[u8], folder: &str, name: &str, len: usize) -> Option<(usize, Vec<u8>)> {
        let at = lookup(file, folder, name)?;
        let data = (at as i64 + read_i32be(file, (at + 0x10) as i64).unwrap() as i64) as usize;
        Some((at, file[data..data + len].to_vec()))
    }

    #[test]
    fn adds_a_copy_and_an_image() {
        let file = shared_file();
        let red = [255u8, 0, 0, 255].repeat(8 * 4);
        let out = add_textures(
            &file,
            &[
                NewTexture {
                    name: "Face.003".into(),
                    source: TextureSource::CopyOf("Face.002".into()),
                },
                NewTexture {
                    name: "Face.004".into(),
                    source: TextureSource::Pixels {
                        format: gx_format::RGB5A3,
                        width: 8,
                        height: 4,
                        data: encode_rgb5a3(8, 4, &red),
                    },
                },
            ],
        )
        .unwrap();
        let parsed = parse_brres(&out).unwrap();
        assert_eq!(parsed.files.iter().filter(|f| f.tag == "TEX0").count(), 4);
        let tex = |n: &str| game_data(&out, "Textures(NW4R)", n, 32).unwrap().1;
        let pal = |n: &str| game_data(&out, "Palettes(NW4R)", n, 8).unwrap().1;
        assert_eq!(tex("Face.003"), vec![7u8; 32]);
        assert_eq!(pal("Face.003"), pal("Face.002"));
        assert_ne!(pal("Face.003"), pal("Face.001"));
        assert_eq!(&tex("Face.004")[..2], &[0xFC, 0x00]);
        // Every sub-file points back at the file's start, and each name is its own.
        for f in ["Face.001", "Face.002", "Face.003", "Face.004"] {
            let (at, _) = game_data(&out, "Textures(NW4R)", f, 0).unwrap();
            assert_eq!(read_i32be(&out, (at + 0x0C) as i64).unwrap(), -(at as i32));
            let name_at =
                (at as i64 + read_i32be(&out, (at + 0x14) as i64).unwrap() as i64) as usize;
            assert_eq!(
                &out[name_at..name_at + f.len() + 1],
                format!("{f}\0").as_bytes()
            );
        }
        // The parser reads the untouched ones as before.
        let textures = list_brres_textures(&parsed).unwrap();
        let img = ppo_brawl_assets::formats::brres::decode_tex0(
            &textures
                .iter()
                .find(|t| t.tex.name == "Face.004")
                .unwrap()
                .tex,
            None,
        )
        .unwrap();
        assert_eq!(&img.rgba[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn a_files_textures_are_cut_to_some() {
        let (tex, pal) = (|v: u8| build_tex0(gx_format::C8, 8, 4, &[v; 32]), |v: u16| build_plt0(2, &[v; 4]));
        let plain = build_tex0(gx_format::I8, 8, 4, &[9; 32]);
        let file = ppo_brawl_assets::formats::brres::build_brres(&[("a", tex(1)), ("b", tex(2)), ("c", plain)], &[("a", pal(3)), ("b", pal(4)), ("d", pal(5))]);
        let all = sizes(&file).unwrap();
        assert_eq!(all.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        for kept in [&["b"][..], &["c"], &["b", "c"], &["c", "d"], &[]] {
            let out = only(&file, |n| kept.contains(&n)).unwrap();
            for (n, pixel, colour) in [("a", Some(1u8), Some([0, 3])), ("b", Some(2), Some([0, 4])), ("c", Some(9), None), ("d", None, Some([0, 5]))] {
                let there = |folder: &str, len: usize| game_data(&out, folder, n, len).map(|d| d.1);
                let is_kept = kept.contains(&n);
                assert_eq!(there("Textures(NW4R)", 32), pixel.filter(|_| is_kept).map(|p| vec![p; 32]), "{n} of {kept:?}");
                assert_eq!(there("Palettes(NW4R)", 2), colour.filter(|_| is_kept).map(|c| c.to_vec()), "{n} of {kept:?}");
            }
            assert!(out.len() <= AROUND + all.iter().filter(|(n, _)| kept.contains(&n.as_str())).map(|(_, s)| s).sum::<usize>());
        }
        // One whose pixels are another's can't be.
        let copy = NewTexture { name: "d".into(), source: TextureSource::CopyOf("a".into()) };
        assert_eq!((sizes(&add_textures(&file, &[copy]).unwrap()), sizes(b"bres")), (None, None));
    }

    #[test]
    fn a_files_textures_are_halved() {
        let decode = |file: &[u8], name: &str| {
            let t = list_brres_textures(&parse_brres(file).unwrap()).unwrap().into_iter().find(|t| t.tex.name == name).unwrap();
            let img = ppo_brawl_assets::formats::brres::decode_tex0(&t.tex, None).unwrap();
            (img.width, img.height, t.tex.mip_count, img.rgba[..4].to_vec())
        };
        // Two halves of one colour each, with and without smaller levels.
        let two: Vec<u8> = (0..128 * 64).flat_map(|i| if i % 128 < 64 { [255, 0, 0, 255] } else { [0, 0, 255, 255] }).collect();
        let img = |w: u32, h: u32| scaled(&Image { width: 128, height: 64, rgba: two.clone() }, w, h);
        let plain = |f: u32| build_tex0(f, 128, 64, &encode(f, &img(128, 64)).unwrap());
        let grey = build_tex0(gx_format::I8, 128, 64, &[60; 128 * 64]);
        let mut levels = build_tex0(gx_format::CMPR, 128, 64, &[encode(gx_format::CMPR, &img(128, 64)).unwrap(), encode(gx_format::CMPR, &img(64, 32)).unwrap()].concat());
        put_i32be(&mut levels, 2, 0x24);
        let indexed = build_tex0(gx_format::C8, 128, 64, &[1; 128 * 64]);
        let small = build_tex0(gx_format::I8, 32, 64, &[1; 32 * 64]);
        let texs = [("cmpr", plain(gx_format::CMPR)), ("grey", grey), ("indexed", indexed), ("levels", levels), ("rgba", plain(gx_format::RGBA8)), ("small", small)];
        let file = ppo_brawl_assets::formats::brres::build_brres(&texs, &[("indexed", build_plt0(2, &[3; 4]))]);
        let can = halves(&file);
        assert_eq!(can, [("cmpr", 4096), ("grey", 8192), ("levels", 5120), ("rgba", 32768)].map(|(n, first)| {
            (n.to_string(), vec![0x40 + first, 0x40 + if n == "levels" { 1024 } else { first / 4 }])
        }));
        let times = |of: &[&str]| of.iter().map(|n| (n.to_string(), 1)).collect::<BTreeMap<_, _>>();
        let out = with_halved(&file, &times(&["cmpr", "grey", "levels", "rgba"])).unwrap();
        for name in ["cmpr", "levels", "rgba"] {
            assert_eq!(decode(&out, name), (64, 32, 1, vec![255, 0, 0, 255]), "{name}");
        }
        assert_eq!(decode(&out, "grey"), (64, 32, 1, vec![60; 4]));
        assert_eq!(decode(&out, "small"), decode(&file, "small"));
        assert_eq!(file.len() - out.len(), can.iter().map(|(_, s)| s[0] - s[1]).sum::<usize>());
        // A palette's stays as it is, and one that is halved twice is a quarter as wide.
        assert!(with_halved(&file, &times(&["indexed"])).is_none());
        let large = ppo_brawl_assets::formats::brres::build_brres(&[("a", build_tex0(gx_format::I8, 256, 256, &[7; 256 * 256]))], &[]);
        assert_eq!(halves(&large), [("a".to_string(), vec![0x40 + 65536, 0x40 + 16384, 0x40 + 4096])]);
        let twice = with_halved(&large, &BTreeMap::from([("a".to_string(), 2)])).unwrap();
        assert_eq!(decode(&twice, "a"), (64, 64, 1, vec![7; 4]));
    }

    #[test]
    fn indexed_pictures_round_trip() {
        let mut rgba = Vec::new();
        for i in 0..(16 * 8) {
            rgba.extend_from_slice(&[
                (i * 2) as u8,
                255 - (i * 2) as u8,
                40,
                if i % 7 == 0 { 0 } else { 255 },
            ]);
        }
        let (indices, palette) = encode_indexed(16, 8, &rgba);
        assert_eq!((indices.len(), palette.len()), (16 * 8, 256));
        let file = new_brres(&[NewTexture {
            name: "InfFace.001".into(),
            source: TextureSource::Indexed {
                width: 16,
                height: 8,
                indices,
                palette,
            },
        }])
        .unwrap();
        assert!(lookup(&file, "Textures(NW4R)", "InfFace.001").is_some());
        assert!(lookup(&file, "Palettes(NW4R)", "InfFace.001").is_some());
        let t = list_brres_textures(&parse_brres(&file).unwrap()).unwrap();
        let img = ppo_brawl_assets::formats::brres::decode_tex0(&t[0].tex, t[0].palette.as_ref())
            .unwrap();
        // 128 colours fit 256: each pixel comes back as RGB5A3 has it.
        for (i, (a, b)) in img.rgba.chunks(4).zip(rgba.chunks(4)).enumerate() {
            if b[3] == 0 {
                assert_eq!(a[3], 0, "pixel {i}");
            } else {
                assert!(
                    (0..3).all(|c| (i32::from(a[c]) - i32::from(b[c])).abs() <= 8),
                    "pixel {i}: {a:?} vs {b:?}"
                );
            }
        }
        // Small: 0x40-byte headers, the pixels, the palette, a few names.
        assert!(file.len() < 0x200 + 16 * 8 + 512, "{}", file.len());
    }

    #[test]
    fn replaces_a_name_it_has() {
        let file = shared_file();
        let out = add_textures(
            &file,
            &[NewTexture {
                name: "Face.001".into(),
                source: TextureSource::CopyOf("Face.002".into()),
            }],
        )
        .unwrap();
        assert_eq!(
            parse_brres(&out)
                .unwrap()
                .files
                .iter()
                .filter(|f| f.tag == "TEX0")
                .count(),
            2
        );
        let pal = |n: &str| game_data(&out, "Palettes(NW4R)", n, 8).unwrap().1;
        assert_eq!(pal("Face.001"), pal("Face.002"));
        assert_eq!(pal("Face.002"), [0xFF; 8]);
    }

    /// The game's lookup (NW4R ResDic::Get): walk the tree by the name's bits.
    fn lookup(file: &[u8], folder: &str, name: &str) -> Option<usize> {
        let root = read_u16be(file, 0x0C).unwrap() as usize + 8;
        let find = |group: usize, name: &[u8]| -> Option<usize> {
            let entry = |i: usize| group + 8 + i * 16;
            let rd16 = |at: usize| read_u16be(file, at as i64).unwrap();
            let mut prev = 0usize;
            let mut cur = rd16(entry(0) + 4) as usize;
            while rd16(entry(cur)) < rd16(entry(prev)) {
                prev = cur;
                let id = rd16(entry(cur));
                cur = if id_bit(name, id) {
                    rd16(entry(cur) + 6)
                } else {
                    rd16(entry(cur) + 4)
                } as usize;
            }
            let name_at =
                (group as i64 + read_i32be(file, (entry(cur) + 8) as i64).unwrap() as i64) as usize;
            (file[name_at..name_at + name.len()] == *name && file[name_at + name.len()] == 0).then(
                || {
                    (group as i64 + read_i32be(file, (entry(cur) + 12) as i64).unwrap() as i64)
                        as usize
                },
            )
        };
        let g = find(root, folder.as_bytes())?;
        find(g, name.as_bytes())
    }
}
