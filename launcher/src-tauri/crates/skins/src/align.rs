//! Aligning a costume's skeleton with the stock costume's (docs/design/skins-library.md §10).
//!
//! Online, a skin must have exactly the skeleton of the costume it stands in for (`skin_check`'s
//! `same_skeletons`, byte for byte): hitboxes and hurtboxes ride on bones, so a bind pose a millionth
//! off is, in time, a different game on the two machines. Most skins people make are the stock
//! model re-exported from a 3D tool, which writes the same bones with float noise (1e-6 in the
//! matrices, a few thousandths in a translation), -0.0 for 0.0, 360 for 0 degrees, and the
//! "fixed transform" flags recomputed. [`align_skeleton`] writes the stock costume's bone records
//! (flags, scale, rotation, translation, matrices) into such a skin, so it plays exactly as the stock
//! costume does; the mesh moves by at most the tolerances below, which no one can see.
//!
//! Only a skin with the stock skeleton's models, bones, names, parents and billboard modes is
//! aligned, and only when every value is within the tolerances; anything else (a moved face bone,
//! another model) is left as it is and stays offline only.

use skin_check::Costume;

/// Translation and scale: this much plus a thousandth of the value (fighters are about 15 units
/// tall).
pub const MOVE_TOLERANCE: f32 = 0.01;
/// Rotation, in degrees (modulo 360).
pub const TURN_TOLERANCE: f32 = 0.1;
/// Bone flags that only say what a bone's values already are (no transform, fixed translation,
/// rotation and scale, uniform scale): tools recompute them.
const DERIVED_FLAGS: u32 = 0x1F;

/// What [`align_skeleton`] changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Alignment {
    /// The archive with the stock bone records.
    pub arc: Vec<u8>,
    /// Bones whose record changed.
    pub bones: usize,
    /// The largest translation or scale and rotation (degrees) difference.
    pub moved: f32,
    pub turned: f32,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    u32_at(b, at).map(|v| v as i32)
}

/// A resource group's entries' data offsets (absolute), the root entry left out.
fn group(b: &[u8], g: usize) -> Option<Vec<usize>> {
    let count = usize::try_from(i32_at(b, g + 4)?).ok().filter(|&c| c <= 4096)?;
    (1..=count).map(|k| usize::try_from(g as i64 + i64::from(i32_at(b, g + 8 + k * 16 + 12)?)).ok()).collect()
}

/// Each model's bone records (absolute offsets in the archive), by bone number, in skin_check's
/// order of models (archive entries, then the BRRES's folders and files).
fn bone_records(arc: &[u8]) -> Option<Vec<Vec<usize>>> {
    let count = usize::from(u16::from_be_bytes(arc.get(6..8)?.try_into().ok()?));
    let mut models = Vec::new();
    let mut off = 0x40usize;
    for _ in 0..count {
        let size = usize::try_from(i32_at(arc, off + 4)?).ok()?;
        let start = off + 0x20;
        let data = arc.get(start..start + size)?;
        if data.starts_with(b"bres") {
            let root = usize::from(u16::from_be_bytes(data.get(0x0C..0x0E)?.try_into().ok()?));
            for folder in group(data, root + 8)? {
                for f in group(data, folder)? {
                    if data.get(f..f + 4) != Some(b"MDL0".as_slice()) {
                        continue;
                    }
                    let bones_group = f + usize::try_from(i32_at(data, f + 0x14)?).ok()?;
                    let mut by_number = Vec::new();
                    for at in group(data, bones_group)? {
                        let number = usize::try_from(i32_at(data, at + 0x0C)?).ok()?;
                        by_number.push((number, start + at));
                    }
                    by_number.sort_unstable();
                    if by_number.iter().enumerate().any(|(i, (n, _))| *n != i) {
                        return None;
                    }
                    models.push(by_number.into_iter().map(|(_, at)| at).collect());
                }
            }
        }
        off = (start + size + 0x1F) & !0x1F;
    }
    Some(models)
}

/// A canonical skeleton's records: (name, parent, flags, billboard, SRT and matrices as 33 raw
/// big-endian floats).
struct Record<'a> {
    name: &'a [u8],
    parent: i32,
    flags: u32,
    billboard: u32,
    values: &'a [u8],
}

const FIXED: usize = 4 + 4 + 4 + 0x24 + 0x60;

fn records(skeleton: &[u8]) -> Option<Vec<Record<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < skeleton.len() {
        let end = at + skeleton[at..].iter().position(|&c| c == 0)?;
        let r = skeleton.get(end + 1..end + 1 + FIXED)?;
        out.push(Record {
            name: &skeleton[at..end],
            parent: i32_at(r, 0)?,
            flags: u32_at(r, 4)?,
            billboard: u32_at(r, 8)?,
            values: &r[12..],
        });
        at = end + 1 + FIXED;
    }
    Some(out)
}

fn float(values: &[u8], k: usize) -> f32 {
    f32::from_be_bytes(values[k * 4..k * 4 + 4].try_into().unwrap())
}

/// `arc` (a costume's archive, unpacked) with the bone records of `stock`, when `skin` (the same
/// file, checked) has the stock skeleton up to the tolerances. None: it hasn't, or nothing differs.
pub fn align_skeleton(arc: &[u8], skin: &Costume, stock: &Costume) -> Option<Alignment> {
    if skin.models.len() != stock.models.len() || skin.misc != stock.misc {
        return None;
    }
    let places = bone_records(arc)?;
    if places.len() != skin.models.len() {
        return None;
    }
    let mut out = arc.to_vec();
    let (mut bones, mut moved, mut turned) = (0, 0f32, 0f32);
    for ((s, t), places) in skin.models.iter().zip(&stock.models).zip(&places) {
        let (rs, rt) = (records(&s.skeleton)?, records(&t.skeleton)?);
        if rs.len() != rt.len() || rs.len() != places.len() {
            return None;
        }
        for ((a, b), &at) in rs.iter().zip(&rt).zip(places) {
            if a.name != b.name || a.parent != b.parent || a.billboard != b.billboard || (a.flags ^ b.flags) & !DERIVED_FLAGS != 0 {
                return None;
            }
            for k in 0..9 {
                let (x, y) = (float(a.values, k), float(b.values, k));
                if (3..6).contains(&k) {
                    let d = ((x - y + 180.0).rem_euclid(360.0) - 180.0).abs();
                    if d.is_nan() || d > TURN_TOLERANCE {
                        return None;
                    }
                    turned = turned.max(d);
                } else {
                    let d = (x - y).abs();
                    if d.is_nan() || d > MOVE_TOLERANCE + 1e-3 * y.abs() {
                        return None;
                    }
                    moved = moved.max(d);
                }
            }
            if a.flags == b.flags && a.values == b.values {
                continue;
            }
            bones += 1;
            // The record: flags (+0x14, the low byte), SRT (+0x20..0x44), matrices (+0x70..0xD0).
            let flags = (u32_at(&out, at + 0x14)? & !0xFF) | (b.flags & 0xFF);
            out[at + 0x14..at + 0x18].copy_from_slice(&flags.to_be_bytes());
            out[at + 0x20..at + 0x44].copy_from_slice(&b.values[..0x24]);
            out[at + 0x70..at + 0xD0].copy_from_slice(&b.values[0x24..]);
        }
    }
    (bones > 0).then_some(Alignment { arc: out, bones, moved, turned })
}

#[cfg(test)]
mod tests {
    use super::*;
    use skin_check::fixtures::{bones, costume};

    fn plain(file: &[u8]) -> Vec<u8> {
        crate::costume_check::unpack(file).unwrap()
    }

    #[test]
    fn float_noise_is_aligned_to_the_stock_bones() {
        let stock = skin_check::check_costume(&costume(&bones(4), 0x11)).unwrap();
        let mut noisy = bones(4);
        noisy[0].x = -0.0;
        noisy[2].x += 0.004;
        let file = costume(&noisy, 0x22);
        let skin = skin_check::check_costume(&file).unwrap();
        assert!(skin_check::same_skeletons(&skin, &stock).is_err());
        let a = align_skeleton(&plain(&file), &skin, &stock).expect("aligned");
        assert_eq!(a.bones, 2);
        assert!((a.moved - 0.004).abs() < 1e-4);
        let packed = ppo_brawl_assets::formats::lz77::compress_lz77(&a.arc, true);
        let aligned = skin_check::check_costume(&packed).unwrap();
        assert_eq!(skin_check::same_skeletons(&aligned, &stock), Ok(()));
    }

    #[test]
    fn a_moved_bone_is_left_as_it_is() {
        let stock = skin_check::check_costume(&costume(&bones(4), 0x11)).unwrap();
        let mut moved = bones(4);
        moved[2].x = 2.5;
        let file = costume(&moved, 0x11);
        let skin = skin_check::check_costume(&file).unwrap();
        assert_eq!(align_skeleton(&plain(&file), &skin, &stock), None);
        let mut parent = bones(4);
        parent[3].parent = 0;
        let file = costume(&parent, 0x11);
        let skin = skin_check::check_costume(&file).unwrap();
        assert_eq!(align_skeleton(&plain(&file), &skin, &stock), None);
    }

    #[test]
    fn the_same_skeleton_needs_nothing() {
        let stock = skin_check::check_costume(&costume(&bones(4), 0x11)).unwrap();
        let file = costume(&bones(4), 0x22);
        let skin = skin_check::check_costume(&file).unwrap();
        assert_eq!(align_skeleton(&plain(&file), &skin, &stock), None);
    }
}
