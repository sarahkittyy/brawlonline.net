//! Checks of a costume file before it is enabled (docs/design/skins-library.md §4).
//!
//! - It is a costume: an ARC (Nintendo LZ77 compressed or not) holding a BRRES with a model.
//! - It fits: unpacked, it must leave the fighter's resource block room for the fighter's own
//!   files (P+ Modding Tool's CostumeMemory.cs: 0x553400 bytes for the fighter, its moveset and
//!   MotionEtc staying resident, about 240 KB to spare).
//! - Its skeleton is the fighter's: the same bones (names, parents) in the same order with the same
//!   bind pose as the build's own costume of the slot it stands for. Hurtboxes, hitboxes and the ECB
//!   ride on bones, and in an online match this machine plays the fighter from this file while the
//!   other plays it from its own costume, so a different skeleton is a different game (a desync).
//!   Bind poses are compared within 1e-3.

use ppo_brawl_assets::formats::arc::{is_arc, parse_arc};
use ppo_brawl_assets::formats::brres::read_resource_group;
use ppo_brawl_assets::formats::lz77::{decompress, detect_compression};
use ppo_brawl_assets::js::{read_f32be, read_i32be, read_u16be, read_u32be};
use serde::{Deserialize, Serialize};

/// The fighter's resource block (CostumeMemory.cs).
pub const FIGHTER_BLOCK: u64 = 0x553400;
/// What is kept free of it.
pub const HEADROOM: u64 = 240 * 1024;
/// The largest costume file taken at all (unpacked).
pub const MAX_COSTUME: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<String>,
    pub srt: [f32; 9],
}

/// A costume file as checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Costume {
    /// The ARC unpacked.
    pub unpacked: Vec<u8>,
    pub bones: Vec<Bone>,
}

/// The file unpacked (an LZ77 stream or the ARC itself).
pub fn unpack(file: &[u8]) -> Result<Vec<u8>, String> {
    let raw = if is_arc(file) {
        file.to_vec()
    } else if detect_compression(file).is_some() {
        decompress(file).map_err(|e| format!("not a costume: {e}"))?
    } else {
        return Err("not a costume file".into());
    };
    if raw.len() as u64 > MAX_COSTUME {
        return Err("too large".into());
    }
    if !is_arc(&raw) {
        return Err("not a costume file".into());
    }
    Ok(raw)
}

/// Reads the model's skeleton out of a costume file.
pub fn read_costume(file: &[u8]) -> Result<Costume, String> {
    let unpacked = unpack(file)?;
    let arc = parse_arc(&unpacked).map_err(|e| e.to_string())?;
    for entry in &arc.entries {
        let data = if detect_compression(&entry.data).is_some() && !entry.data.starts_with(b"bres")
        {
            match decompress(&entry.data) {
                Ok(d) => d,
                Err(_) => continue,
            }
        } else {
            entry.data.clone()
        };
        if !data.starts_with(b"bres") {
            continue;
        }
        if let Some(at) = first_model(&data) {
            let bones = mdl0_bones(&data, at)?;
            return Ok(Costume { unpacked, bones });
        }
    }
    Err("the file has no model".into())
}

fn name_at(buf: &[u8], at: i64) -> Option<String> {
    if at <= 0 || at as usize >= buf.len() {
        return None;
    }
    let s = &buf[at as usize..];
    let end = s.iter().position(|&c| c == 0)?;
    Some(String::from_utf8_lossy(&s[..end]).into_owned())
}

/// Where the first MDL0 of a BRRES starts.
fn first_model(brres: &[u8]) -> Option<usize> {
    let root = read_u16be(brres, 0x0C).ok()? as i64;
    for folder in read_resource_group(brres, root + 8).ok()? {
        for f in read_resource_group(brres, folder.data_offset).ok()? {
            let at = usize::try_from(f.data_offset).ok()?;
            if brres.get(at..at + 4) == Some(b"MDL0") {
                return Some(at);
            }
        }
    }
    None
}

/// The bones of the MDL0 at `at` of a BRRES (BrawlLib MDL0.cs / MDL0Bone): the Bones group
/// (section 1), each bone's name (in the BRRES's string table, hence the whole file), parent (by
/// name) and scale / rotation / translation.
pub fn mdl0_bones(brres: &[u8], at: usize) -> Result<Vec<Bone>, String> {
    let bad = || "the model is damaged".to_string();
    if brres.len() < at + 0x40 || &brres[at..at + 4] != b"MDL0" {
        return Err(bad());
    }
    let mdl = brres;
    let base = at as i64;
    let version = read_u32be(mdl, base + 8).map_err(|_| bad())?;
    if !(8..=11).contains(&version) {
        return Err(format!("unknown model version {version}"));
    }
    // Section offsets follow the header's 0x10 bytes; Bones is the second.
    let group = base + read_i32be(mdl, base + 0x10 + 4).map_err(|_| bad())? as i64;
    if group <= base || group as usize + 8 > mdl.len() {
        return Err(bad());
    }
    let count = read_i32be(mdl, group + 4).map_err(|_| bad())?;
    if !(1..=1024).contains(&count) {
        return Err(bad());
    }
    let mut raw: Vec<(i64, String, i64, [f32; 9], i32)> = Vec::new();
    for i in 1..=count as i64 {
        let e = group + 8 + i * 16;
        let data = group + read_i32be(mdl, e + 12).map_err(|_| bad())? as i64;
        if data <= 0 || data as usize + 0xD0 > mdl.len() {
            return Err(bad());
        }
        let name = name_at(
            mdl,
            data + read_i32be(mdl, data + 8).map_err(|_| bad())? as i64,
        )
        .ok_or_else(bad)?;
        let index = read_i32be(mdl, data + 0x0C).map_err(|_| bad())?;
        let mut srt = [0f32; 9];
        for (k, v) in srt.iter_mut().enumerate() {
            *v = read_f32be(mdl, data + 0x20 + k as i64 * 4).map_err(|_| bad())?;
        }
        let parent = read_i32be(mdl, data + 0x5C).map_err(|_| bad())? as i64;
        raw.push((
            data,
            name,
            if parent == 0 { 0 } else { data + parent },
            srt,
            index,
        ));
    }
    raw.sort_by_key(|b| b.4);
    let names: Vec<(i64, String)> = raw.iter().map(|b| (b.0, b.1.clone())).collect();
    Ok(raw
        .into_iter()
        .map(|(_, name, parent, srt, _)| Bone {
            name,
            parent: if parent == 0 {
                None
            } else {
                names.iter().find(|n| n.0 == parent).map(|n| n.1.clone())
            },
            srt,
        })
        .collect())
}

/// How a skin's skeleton compares with the build's costume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BoneCheck {
    Same,
    /// Other bones, or the same ones in another order or pose.
    Different,
    /// The build's costume could not be read to compare.
    Unknown,
}

pub fn compare_bones(skin: &[Bone], stock: &[Bone]) -> BoneCheck {
    if skin.len() != stock.len() {
        return BoneCheck::Different;
    }
    // Scale and translation within 1e-3 (relative past 1); rotations in degrees, 180 and -180 the same.
    let close = |a: &[f32; 9], b: &[f32; 9]| {
        a.iter().zip(b).enumerate().all(|(i, (x, y))| {
            if (3..6).contains(&i) {
                ((x - y + 180.0).rem_euclid(360.0) - 180.0).abs() <= 1e-2
            } else {
                (x - y).abs() <= 1e-3 * (1.0 + y.abs())
            }
        })
    };
    if skin
        .iter()
        .zip(stock)
        .all(|(a, b)| a.name == b.name && a.parent == b.parent && close(&a.srt, &b.srt))
    {
        BoneCheck::Same
    } else {
        BoneCheck::Different
    }
}

/// Whether a costume of `unpacked` bytes fits beside the fighter's resident files
/// (`resident`: the moveset and MotionEtc, unpacked).
pub fn fits(unpacked: u64, resident: u64) -> bool {
    unpacked + resident + HEADROOM <= FIGHTER_BLOCK
}

#[cfg(test)]
pub(crate) mod testing {
    use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
    use ppo_brawl_assets::js::{put_f32be, put_i32be, put_u32be};

    /// An MDL0 with `bones` (name, parent index or -1, translation x).
    pub fn mdl0(bones: &[(&str, i32, f32)]) -> Vec<u8> {
        let header = 0x10 + 14 * 4 + 8;
        let group = header;
        let group_len = 8 + (bones.len() + 1) * 16;
        let first_bone = (group + group_len).div_ceil(16) * 16;
        let bone_len = 0xD0;
        let names_at = first_bone + bones.len() * bone_len;
        let mut names = Vec::new();
        let mut name_offs = Vec::new();
        for (n, _, _) in bones {
            names.extend_from_slice(&(n.len() as u32).to_be_bytes());
            name_offs.push(names_at + names.len());
            names.extend_from_slice(n.as_bytes());
            names.push(0);
            while names.len() % 4 != 0 {
                names.push(0);
            }
        }
        let mut m = vec![0u8; names_at];
        m.extend_from_slice(&names);
        m[..4].copy_from_slice(b"MDL0");
        let len = m.len() as u32;
        put_u32be(&mut m, len, 4);
        put_u32be(&mut m, 11, 8);
        put_i32be(&mut m, group as i32, 0x14);
        put_i32be(&mut m, bones.len() as i32, group + 4);
        for (i, (_, parent, tx)) in bones.iter().enumerate() {
            let b = first_bone + i * bone_len;
            let e = group + 8 + (i + 1) * 16;
            put_i32be(&mut m, (b - group) as i32, e + 12);
            put_i32be(&mut m, name_offs[i] as i32 - b as i32, b + 8);
            put_i32be(&mut m, i as i32, b + 0x0C);
            put_f32be(&mut m, 1.0, b + 0x20);
            put_f32be(&mut m, *tx, b + 0x38);
            if *parent >= 0 {
                let p = first_bone + *parent as usize * bone_len;
                put_i32be(&mut m, p as i32 - b as i32, b + 0x5C);
            }
        }
        m
    }

    /// A costume file (ARC with a BRRES holding the model), unpacked.
    pub fn costume(bones: &[(&str, i32, f32)]) -> Vec<u8> {
        let model = mdl0(bones);
        let brres = brres_with_model(&model);
        build_arc(
            "FitTest00",
            &[ArcBuildFile {
                r#type: 2,
                file_index: 0,
                data: &brres,
            }],
        )
    }

    pub fn brres_with_model(model: &[u8]) -> Vec<u8> {
        // One folder "3DModels(NW4R)" with one entry; the parser reads groups by offset only.
        let mut out = vec![0u8; 0x100];
        out[..4].copy_from_slice(b"bres");
        out[4] = 0xFE;
        out[5] = 0xFF;
        out[0x0D] = 0x10;
        out[0x10..0x14].copy_from_slice(b"root");
        let root_group = 0x18;
        put_i32be(&mut out, 1, root_group + 4);
        let folder_group = 0x40;
        put_i32be(
            &mut out,
            (folder_group - root_group) as i32,
            root_group + 8 + 16 + 12,
        );
        put_i32be(
            &mut out,
            (0xC0 - root_group) as i32,
            root_group + 8 + 16 + 8,
        );
        put_i32be(&mut out, 1, folder_group + 4);
        put_i32be(
            &mut out,
            (0x100 - folder_group) as i32,
            folder_group + 8 + 16 + 12,
        );
        put_i32be(
            &mut out,
            (0xE0 - folder_group) as i32,
            folder_group + 8 + 16 + 8,
        );
        out[0xC0..0xC0 + 14].copy_from_slice(b"3DModels(NW4R)");
        out[0xE0..0xE4].copy_from_slice(b"Fit\0");
        out.extend_from_slice(model);
        let len = out.len() as u32;
        put_u32be(&mut out, len, 8);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::costume;
    use super::*;
    use ppo_brawl_assets::formats::lz77::compress_lz77;

    const SKELETON: [(&str, i32, f32); 3] =
        [("TopN", -1, 0.0), ("TransN", 0, 0.0), ("HipN", 1, 3.5)];

    #[test]
    fn reads_bones_packed_or_not() {
        let file = costume(&SKELETON);
        let c = read_costume(&file).unwrap();
        assert_eq!(
            c.bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
            ["TopN", "TransN", "HipN"]
        );
        assert_eq!(c.bones[2].parent.as_deref(), Some("TransN"));
        assert_eq!(c.bones[2].srt[6], 3.5);
        assert_eq!(
            read_costume(&compress_lz77(&file, true)).unwrap().bones,
            c.bones
        );
        assert!(read_costume(b"not a costume at all, just text").is_err());
    }

    #[test]
    fn compares_skeletons() {
        let stock = read_costume(&costume(&SKELETON)).unwrap().bones;
        assert_eq!(compare_bones(&stock, &stock), BoneCheck::Same);
        let moved = read_costume(&costume(&[
            ("TopN", -1, 0.0),
            ("TransN", 0, 0.0),
            ("HipN", 1, 3.6),
        ]))
        .unwrap()
        .bones;
        assert_eq!(compare_bones(&moved, &stock), BoneCheck::Different);
        let turned = read_costume(&costume(&[
            ("TopN", -1, 0.0),
            ("TransN", 0, 0.0),
            ("HipN", 1, 3.5),
        ]))
        .unwrap()
        .bones;
        let mut half = turned.clone();
        half[1].srt[3] = 180.0;
        let mut other_half = turned.clone();
        other_half[1].srt[3] = -180.0;
        assert_eq!(compare_bones(&half, &other_half), BoneCheck::Same);
        let renamed = read_costume(&costume(&[
            ("TopN", -1, 0.0),
            ("TransN", 0, 0.0),
            ("Hip", 1, 3.5),
        ]))
        .unwrap()
        .bones;
        assert_eq!(compare_bones(&renamed, &stock), BoneCheck::Different);
        assert_eq!(compare_bones(&stock[..2], &stock), BoneCheck::Different);
    }

    #[test]
    fn fits_the_fighter_block() {
        assert!(fits(700_000, 3_600_000));
        assert!(!fits(2_000_000, 3_600_000));
    }
}
