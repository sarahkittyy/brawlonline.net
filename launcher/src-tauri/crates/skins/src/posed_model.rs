//! A costume's model changed for a photograph (docs/design/skins-library.md §5.1): turned towards the
//! camera, or with nothing but its head drawn. The game then draws it with its own shaders, props and
//! animation, and the pictures a skin came without are made of that (portraits.rs). Only the preview
//! Dolphin's card overlay ever has these files.

use crate::costume_check::unpack;
use crate::thumbnails::models;
use ppo_brawl_assets::formats::brres::read_resource_group;
use ppo_brawl_assets::js::{read_f32be, read_i32be, read_u16be, read_u32be, read_u8};
use std::collections::BTreeMap;

/// The bone everything of the head hangs from: R.O.B.'s has another name, and some have a neck alone
/// (Pikachu, Sonic). Kirby, Jigglypuff and Meta Knight are all head: they have none.
const HEAD: [&str; 3] = ["HeadN", "Head1N", "NeckN"];
/// The bone the whole body hangs from, under the one the game faces the fighter with.
const TURNS: &str = "YRotN";
/// A vertex is the head's when this much of its weight is on the head's bones.
const HEAD_WEIGHT: f32 = 0.5;

/// Bone flags of a rotation left out (no transform at all, no rotation): the game then ignores the
/// record's. BrawlLib BoneFlags: NoTransform, FixedRotation.
const NO_TRANSFORM: u32 = 0x1 | 0x4;

struct Bone {
    /// Its record.
    at: usize,
    name: String,
    /// Its parent's record.
    parent: Option<usize>,
    /// The matrix its vertices name.
    matrix: u32,
}

fn usize_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(read_i32be(b, at as i64).ok()?).ok()
}

/// Where the BRRESes of an ARC start.
fn brreses(arc: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0x40;
    for _ in 0..read_u16be(arc, 6).unwrap_or(0) {
        let Some(size) = usize_at(arc, at + 4) else { break };
        let data = at + 0x20;
        if arc.get(data..data + 4) == Some(b"bres") {
            out.push(data);
        }
        at = (data + size).div_ceil(0x20) * 0x20;
    }
    out
}

/// A section of the model at `at`: its entries (name, where it is).
fn section(b: &[u8], at: usize, index: usize) -> Option<Vec<(String, usize)>> {
    let offset = usize_at(b, at + 0x10 + index * 4)?;
    if offset == 0 {
        return Some(Vec::new());
    }
    let entries = read_resource_group(b, (at + offset) as i64).ok()?;
    Some(entries.into_iter().filter_map(|e| Some((e.name, usize::try_from(e.data_offset).ok()?))).collect())
}

fn bones(b: &[u8], at: usize) -> Option<Vec<Bone>> {
    section(b, at, 1)?
        .into_iter()
        .map(|(name, bone)| {
            let up = read_i32be(b, bone as i64 + 0x5C).ok()?;
            let parent = if up == 0 { None } else { Some(usize::try_from(bone as i64 + i64::from(up)).ok()?) };
            Some(Bone { at: bone, name, parent, matrix: read_u32be(b, bone as i64 + 0x10).ok()? })
        })
        .collect()
}

/// How much of each matrix' weight is on the head's bones. `None`: the model has no head.
fn head_weights(b: &[u8], at: usize) -> Option<BTreeMap<u32, f32>> {
    let bones = bones(b, at)?;
    let head = HEAD.iter().find_map(|name| bones.iter().find(|b| b.name == *name))?.at;
    let by_record: BTreeMap<usize, &Bone> = bones.iter().map(|b| (b.at, b)).collect();
    let of_head = |bone: &Bone| {
        let mut up = Some(bone.at);
        // (A chain can be no longer than there are bones.)
        for _ in 0..=bones.len() {
            match up {
                Some(record) if record == head => return true,
                Some(record) => up = by_record.get(&record).and_then(|b| b.parent),
                None => return false,
            }
        }
        false
    };
    let mut weights: BTreeMap<u32, f32> = bones.iter().map(|b| (b.matrix, f32::from(u8::from(of_head(b))))).collect();
    // Matrices blended of several bones'.
    for (_, mut i) in section(b, at, 0)?.into_iter().filter(|(name, _)| name == "NodeMix").map(|(n, o)| (n, o as i64)) {
        loop {
            match read_u8(b, i).ok()? {
                0 => i += 1,
                1 => break,
                3 => {
                    let to = u32::from(read_u16be(b, i + 1).ok()?);
                    let count = i64::from(read_u8(b, i + 3).ok()?);
                    let mut sum = 0.0;
                    for k in 0..count {
                        let from = u32::from(read_u16be(b, i + 4 + k * 6).ok()?);
                        sum += weights.get(&from).copied().unwrap_or(0.0) * read_f32be(b, i + 6 + k * 6).ok()?;
                    }
                    weights.insert(to, sum);
                    i += 4 + count * 6;
                }
                5 => i += 5,
                _ => return None,
            }
        }
    }
    Some(weights)
}

/// How a vertex of an object is laid out: its bytes, and whether it starts with its matrix' number.
struct Vertex {
    size: usize,
    matrix: bool,
}

/// Read out of the object's own set-up commands (tools don't all keep the header's copy right).
fn vertex(b: &[u8], object: usize) -> Option<Vertex> {
    let from = object + 0x18 + usize_at(b, object + 0x20)?;
    let end = from + usize_at(b, object + 0x18)?;
    let (mut lo, mut hi, mut vat) = (0, 0, [0u32; 3]);
    let mut i = from;
    while i < end {
        match *b.get(i)? {
            0x08 => {
                let value = read_u32be(b, i as i64 + 2).ok()?;
                match *b.get(i + 1)? {
                    0x50 => lo = value,
                    0x60 => hi = value,
                    0x70 => vat[0] = value,
                    0x80 => vat[1] = value,
                    0x90 => vat[2] = value,
                    _ => {}
                }
                i += 6;
            }
            0x10 => i += 5 + (usize::from(read_u16be(b, i as i64 + 1).ok()?) + 1) * 4,
            0x61 => i += 5,
            _ => i += 1,
        }
    }
    let matrices = (lo & 0x1FF).count_ones() as usize;
    let part = |kind: u32| match kind & 3 {
        0 => Some(0),
        2 => Some(1),
        3 => Some(2),
        _ => None, // Direct: the models have none.
    };
    // A normal with its own numbers for the tangents.
    let three = vat[0] >> 31 == 1 && (vat[0] >> 9) & 1 == 1;
    let mut size = matrices + part(lo >> 9)? + part(lo >> 11)? * if three { 3 } else { 1 } + part(lo >> 13)? + part(lo >> 15)?;
    for uv in 0..8 {
        size += part(hi >> (uv * 2))?;
    }
    (size > matrices).then_some(Vertex { size, matrix: lo & 1 == 1 })
}

/// Makes the triangles of a primitive that aren't all the head's draw nothing: their corners become
/// one. `keep` says which vertices are the head's.
fn cull(kind: u8, v: &mut [u8], size: usize, keep: &[bool]) {
    let n = keep.len();
    let copy = |v: &mut [u8], from: usize, to: usize| v.copy_within(from * size..(from + 1) * size, to * size);
    let polygon = match kind {
        0x80 | 0x88 => 4,
        0x90 => 3,
        0x98 => {
            // A strip: a run of others between two of the head's becomes the one before it and, at its
            // end, the one after it, so no triangle spans the run. A run of one can't be cut out so: it
            // stays, a sliver of neck.
            let mut i = 0;
            while i < n {
                if keep[i] {
                    i += 1;
                    continue;
                }
                let end = (i..n).find(|&k| keep[k]).unwrap_or(n);
                let (before, after) = (i.checked_sub(1), (end < n).then_some(end));
                match (before, after) {
                    (Some(b), Some(a)) if end - i > 1 => {
                        (i..end - 1).for_each(|k| copy(v, b, k));
                        copy(v, a, end - 1);
                    }
                    (Some(_), Some(_)) => {}
                    (Some(one), None) | (None, Some(one)) => (i..end).for_each(|k| copy(v, one, k)),
                    (None, None) => (i..end).for_each(|k| copy(v, 0, k)),
                }
                i = end;
            }
            return;
        }
        0xA0 => {
            for i in 0..n {
                if !keep[0] || !keep[i] {
                    copy(v, 0, i);
                }
            }
            return;
        }
        // Lines and points: the models have none.
        _ => return,
    };
    for first in (0..n).step_by(polygon) {
        let end = (first + polygon).min(n);
        if !keep[first..end].iter().all(|&k| k) {
            (first..end).for_each(|k| copy(v, first, k));
        }
    }
}

/// Leaves only the head of the model at `at` drawn: how many of its vertices are, and of how many.
fn only_head(b: &mut [u8], at: usize) -> Option<(usize, usize)> {
    let version = read_u32be(b, at as i64 + 8).ok()?;
    if !(8..=11).contains(&version) {
        return None;
    }
    // (A model beside the body, with no head: none of it.)
    let weights = head_weights(b, at).unwrap_or_default();
    let is_head = |matrix: u32| weights.get(&matrix).copied().unwrap_or(0.0) >= HEAD_WEIGHT;
    let (mut kept, mut all) = (0, 0);
    for (_, object) in section(b, at, if version >= 10 { 10 } else { 8 })? {
        let layout = vertex(b, object)?;
        let whole = u32::try_from(read_i32be(b, object as i64 + 8).ok()?).ok();
        let from = object + 0x24 + usize_at(b, object + 0x2C)?;
        let end = (from + usize_at(b, object + 0x24)?).min(b.len());
        // The matrices loaded, by place.
        let mut loaded = [0u32; 16];
        let mut i = from;
        while i < end {
            match b[i] {
                0x20 => {
                    let place = usize::from(read_u16be(b, i as i64 + 3).ok()? & 0xFFF) / 12;
                    *loaded.get_mut(place)? = u32::from(read_u16be(b, i as i64 + 1).ok()?);
                    i += 5;
                }
                0x28 | 0x30 | 0x38 => i += 5,
                op @ 0x80..=0xBF => {
                    let n = usize::from(read_u16be(b, i as i64 + 1).ok()?);
                    let v = b.get_mut(i + 3..i + 3 + n * layout.size)?;
                    let keep: Vec<bool> = (0..n)
                        .map(|k| match whole {
                            Some(matrix) if !layout.matrix => is_head(matrix),
                            _ => loaded.get(usize::from(v[k * layout.size]) / 3).is_some_and(|&m| is_head(m)),
                        })
                        .collect();
                    kept += keep.iter().filter(|&&k| k).count();
                    all += n;
                    cull(op & 0xF8, v, layout.size, &keep);
                    i += 3 + n * layout.size;
                }
                _ => i += 1,
            }
        }
    }
    Some((kept, all))
}

/// Turns the model at `at` by `degrees` about the vertical. The bone gets another name with it: animations
/// find bones by name, and one they don't find stays as the model has it.
fn turn(b: &mut [u8], at: usize, degrees: f32) -> Option<()> {
    let bone = bones(b, at)?.into_iter().find(|b| b.name == TURNS)?.at;
    let flags = read_u32be(b, bone as i64 + 0x14).ok()? & !NO_TRANSFORM;
    let y = read_f32be(b, bone as i64 + 0x30).ok()? + degrees;
    let name = bone + usize_at(b, bone + 8)?;
    *b.get_mut(name)? = b'_';
    b.get_mut(bone + 0x14..bone + 0x18)?.copy_from_slice(&flags.to_be_bytes());
    b.get_mut(bone + 0x30..bone + 0x34)?.copy_from_slice(&y.to_be_bytes());
    Some(())
}

/// A costume file for a photograph, unpacked, and how much of what it draws is the head's (0 to 1).
pub struct Posed {
    pub arc: Vec<u8>,
    pub head: f32,
}

/// The costume `pac` turned by `degrees` towards the camera; `head`: with only its head drawn.
pub fn pose(pac: &[u8], degrees: f32, head: bool) -> Result<Posed, String> {
    let mut arc = unpack(pac)?;
    let (mut kept, mut all) = (0, 0);
    for m in brreses(&arc).into_iter().flat_map(|at| models(&arc, at)).collect::<Vec<_>>() {
        let _ = turn(&mut arc, m, degrees);
        if head {
            let (k, n) = only_head(&mut arc, m).ok_or("the model can't be read")?;
            kept += k;
            all += n;
        }
    }
    Ok(Posed { arc, head: if all == 0 { 0.0 } else { kept as f32 / all as f32 } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::costume_check::testing::costume;

    /// The corners left of a primitive of one byte to a vertex, `head` marking the head's.
    fn culled(kind: u8, head: &str) -> Vec<u8> {
        let mut v: Vec<u8> = (0..head.len() as u8).collect();
        cull(kind, &mut v, 1, &head.chars().map(|c| c == 'h').collect::<Vec<_>>());
        v
    }

    #[test]
    fn only_triangles_all_of_the_head_are_drawn() {
        assert_eq!(culled(0x90, "hhhhh."), [0, 1, 2, 3, 3, 3]);
        assert_eq!(culled(0x80, "hhhh.hhh"), [0, 1, 2, 3, 4, 4, 4, 4]);
        assert_eq!(culled(0xA0, "hh.h"), [0, 1, 0, 3]);
        assert_eq!(culled(0xA0, ".hhh"), [0, 0, 0, 0]);
        // A strip: whatever is not the head's is one of its neighbours of the head's.
        assert_eq!(culled(0x98, "hhh...hhh"), [0, 1, 2, 2, 2, 6, 6, 7, 8]);
        assert_eq!(culled(0x98, "..hhh.."), [2, 2, 2, 3, 4, 4, 4]);
        assert_eq!(culled(0x98, "...."), [0, 0, 0, 0]);
    }

    #[test]
    fn what_hangs_from_the_head_is_the_heads() {
        let mut arc = costume(&[("TopN", -1, 0.0), ("NeckN", 0, 1.0), ("HeadN", 1, 1.0), ("Hair", 2, 1.0), ("Arm", 0, 1.0)]);
        let model = models(&arc, brreses(&arc)[0])[0];
        // (The bones of a test's model all have matrix 0.)
        for (i, bone) in bones(&arc, model).unwrap().iter().enumerate() {
            arc[bone.at + 0x13] = i as u8;
        }
        let weights: Vec<f32> = head_weights(&arc, model).unwrap().into_values().collect();
        assert_eq!(weights, [0.0, 0.0, 1.0, 1.0, 0.0]);
        let no_head = costume(&[("TopN", -1, 0.0), ("Arm", 0, 1.0)]);
        assert!(head_weights(&no_head, models(&no_head, brreses(&no_head)[0])[0]).is_none());
    }

    #[test]
    fn a_turned_model_keeps_its_turn_whatever_the_animation() {
        let arc = costume(&[("TopN", -1, 0.0), ("YRotN", 0, 1.0), ("HeadN", 1, 1.0)]);
        let turned = pose(&arc, -40.0, false).unwrap().arc;
        assert_eq!(turned.len(), arc.len());
        let of = |b: &[u8]| {
            let bone = bones(b, models(b, brreses(b)[0])[0]).unwrap().remove(1);
            (bone.name, read_f32be(b, bone.at as i64 + 0x30).unwrap())
        };
        assert_eq!((of(&arc), of(&turned)), (("YRotN".into(), 0.0), ("_RotN".into(), -40.0)));
        assert!(pose(b"not a costume", 0.0, false).is_err());
    }
}
