//! Which of a stage's models are only behind the fight: what Potato Mode leaves out (docs/design/stages.md §2.1).

use crate::collision::{self, Line};
use crate::fit::{is_seen, TRAINER};
use crate::model::Models;
use crate::pac::{StageFile, MODEL};
use ppo_brawl_assets::formats::brres::read_resource_group;
use ppo_brawl_assets::formats::lz77::compress_lz77;
use std::collections::HashMap;

/// A point, or a bone's place: where its x, y and z axes and its middle are.
type Point = [f32; 3];
pub(crate) type Place = [Point; 4];

pub(crate) fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn shifted(at: usize, by: i32) -> Option<usize> {
    at.checked_add_signed(by as isize)
}

/// What the resource group at `at` lists: names, and where each is.
pub(crate) fn group(b: &[u8], at: usize) -> Option<Vec<(String, usize)>> {
    let entries = read_resource_group(b, i64::try_from(at).ok()?).ok()?;
    entries.into_iter().map(|e| Some((e.name, usize::try_from(e.data_offset).ok()?))).collect()
}

/// Where the MDL0s of the BRRES `b` are.
pub(crate) fn models_of(b: &[u8]) -> Option<Vec<usize>> {
    let folders = group(b, usize::from(u16_at(b, 0x0C)?) + 8)?;
    let models = folders.into_iter().find(|(name, _)| name == "3DModels(NW4R)");
    Some(models.map_or_else(|| Some(Vec::new()), |(_, at)| group(b, at))?.into_iter().map(|(_, at)| at).collect())
}

/// Where the things in the `list`th list of the MDL0 at `model` are: 2 is its vertices, 10 its objects (two less before
/// furs came in).
fn listed(b: &[u8], model: usize, list: usize) -> Option<Vec<usize>> {
    let list = if list < 6 || i32_at(b, model + 8)? >= 10 { list } else { list - 2 };
    let of = match i32_at(b, model + 0x10 + list * 4)? {
        0 => Vec::new(),
        at => group(b, shifted(model, at)?)?,
    };
    Some(of.into_iter().map(|(_, at)| at).collect())
}

fn f32_at(b: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_bits(i32_at(b, at)? as u32))
}

pub(crate) fn put(place: &Place, p: Point) -> Point {
    std::array::from_fn(|k| place[0][k] * p[0] + place[1][k] * p[1] + place[2][k] * p[2] + place[3][k])
}

/// Where each matrix of the MDL0 at `model` puts its vertices, every bone at rest. (One that several bones share has them
/// where they are at rest already.)
pub(crate) fn places(b: &[u8], model: usize) -> Option<HashMap<u32, Place>> {
    let bones = group(b, shifted(model, i32_at(b, model + 0x14)?)?)?;
    let mut by_record: HashMap<usize, Place> = HashMap::new();
    let mut out = HashMap::new();
    // (A bone's parent comes before it.)
    for (_, at) in bones {
        let v = |k: usize| f32_at(b, at + 0x20 + k * 4);
        let (sin, cos): (Vec<f32>, Vec<f32>) = (3..6).map(|k| Some(v(k)?.to_radians().sin_cos())).collect::<Option<Vec<_>>>()?.into_iter().unzip();
        let turned = |mut p: Point| {
            for (k, (one, two)) in [(1, 2), (2, 0), (0, 1)].into_iter().enumerate() {
                (p[one], p[two]) = (p[one] * cos[k] - p[two] * sin[k], p[one] * sin[k] + p[two] * cos[k]);
            }
            p
        };
        let own: Place = [turned([v(0)?, 0.0, 0.0]), turned([0.0, v(1)?, 0.0]), turned([0.0, 0.0, v(2)?]), [v(6)?, v(7)?, v(8)?]];
        let up = match i32_at(b, at + 0x5C)? {
            0 => None,
            by => by_record.get(&shifted(at, by)?),
        };
        let whole = up.map_or(own, |up| {
            let middle = up[3];
            let axis = |p: Point| {
                let q = put(up, p);
                std::array::from_fn(|k| q[k] - middle[k])
            };
            [axis(own[0]), axis(own[1]), axis(own[2]), put(up, own[3])]
        });
        by_record.insert(at, whole);
        out.insert(i32_at(b, at + 0x10)? as u32, whole);
    }
    Some(out)
}

/// The points of the vertex list at `at`.
pub(crate) fn points(b: &[u8], at: usize) -> Option<Vec<Point>> {
    let data = shifted(at, i32_at(b, at + 8)?)?;
    let axes = if i32_at(b, at + 0x14)? == 0 { 2 } else { 3 };
    let kind = i32_at(b, at + 0x18)?;
    let by = 1.0 / (1u64 << (*b.get(at + 0x1C)? & 0x1F)) as f32;
    let size = match kind {
        0 | 1 => 1,
        2 | 3 => 2,
        4 => 4,
        _ => return None,
    };
    (0..usize::from(u16_at(b, at + 0x1E)?))
        .map(|i| {
            let mut p = [0.0; 3];
            for (k, v) in p.iter_mut().enumerate().take(axes) {
                let at = data + (i * axes + k) * size;
                *v = match kind {
                    0 => f32::from(*b.get(at)?) * by,
                    1 => f32::from(*b.get(at)? as i8) * by,
                    2 => f32::from(u16_at(b, at)?) * by,
                    3 => f32::from(u16_at(b, at)? as i16) * by,
                    _ => f32_at(b, at)?,
                };
            }
            Some(p)
        })
        .collect()
}

/// How a vertex of an object is laid out: its bytes, its matrix' number first, and where its point's is, in how many bytes.
struct Vertex {
    size: usize,
    matrix: bool,
    point: usize,
    wide: bool,
}

/// Read out of the object's set-up commands.
fn vertex(b: &[u8], object: usize) -> Option<Vertex> {
    let from = shifted(object + 0x18, i32_at(b, object + 0x20)?)?;
    let end = shifted(from, i32_at(b, object + 0x18)?)?.min(b.len());
    let (mut lo, mut hi, mut vat) = (0u32, 0u32, 0u32);
    let mut i = from;
    while i < end {
        match *b.get(i)? {
            0x08 => {
                let value = i32_at(b, i + 2)? as u32;
                match *b.get(i + 1)? {
                    0x50 => lo = value,
                    0x60 => hi = value,
                    0x70 => vat = value,
                    _ => {}
                }
                i += 6;
            }
            0x10 => i += 5 + (usize::from(u16_at(b, i + 1)?) + 1) * 4,
            0x61 => i += 5,
            _ => i += 1,
        }
    }
    // (By number, in one byte or two. None has its values in the object itself.)
    let part = |kind: u32| match kind & 3 {
        0 => Some(0),
        2 => Some(1),
        3 => Some(2),
        _ => None,
    };
    let matrices = (lo & 0x1FF).count_ones() as usize;
    let at = part(lo >> 9)?;
    if at == 0 {
        return None;
    }
    let three = vat >> 31 == 1 && (vat >> 9) & 1 == 1;
    let mut size = matrices + at + part(lo >> 11)? * if three { 3 } else { 1 } + part(lo >> 13)? + part(lo >> 15)?;
    for uv in 0..8 {
        size += part(hi >> (uv * 2))?;
    }
    Some(Vertex { size, matrix: lo & 1 == 1, point: matrices, wide: at == 2 })
}

/// Where each object of the MDL0 at `model` is in the file, and its triangles, every bone at rest. None when it isn't understood.
fn triangles(b: &[u8], model: usize) -> Option<Vec<(usize, Vec<[Point; 3]>)>> {
    let places = places(b, model)?;
    let lists = listed(b, model, 2)?;
    let mut known: HashMap<usize, Vec<Point>> = HashMap::new();
    let mut out = Vec::new();
    for object in listed(b, model, 10)? {
        let of = usize::from(u16_at(b, object + 0x48)?);
        if !known.contains_key(&of) {
            known.insert(of, points(b, *lists.get(of)?)?);
        }
        let points = &known[&of];
        let layout = vertex(b, object)?;
        let whole = u32::try_from(i32_at(b, object + 8)?).ok();
        let from = shifted(object + 0x24, i32_at(b, object + 0x2C)?)?;
        let end = shifted(from, i32_at(b, object + 0x24)?)?.min(b.len());
        let mut loaded = [0u32; 16];
        let mut all = Vec::new();
        let mut i = from;
        while i < end {
            match b[i] {
                0x20 => {
                    *loaded.get_mut(usize::from(u16_at(b, i + 3)? & 0xFFF) / 12)? = u32::from(u16_at(b, i + 1)?);
                    i += 5;
                }
                0x28 | 0x30 | 0x38 => i += 5,
                op @ 0x80..=0xBF => {
                    let n = usize::from(u16_at(b, i + 1)?);
                    let v = b.get(i + 3..i + 3 + n * layout.size)?;
                    let corner = |k: usize| {
                        let v = &v[k * layout.size..];
                        let matrix = match whole {
                            Some(matrix) if !layout.matrix => matrix,
                            _ => *loaded.get(usize::from(v[0]) / 3)?,
                        };
                        let at = if layout.wide { usize::from(u16_at(v, layout.point)?) } else { usize::from(v[layout.point]) };
                        let p = *points.get(at)?;
                        Some(places.get(&matrix).map_or(p, |place| put(place, p)))
                    };
                    let p = (0..n).map(corner).collect::<Option<Vec<_>>>()?;
                    match op & 0xF8 {
                        0x80 | 0x88 => all.extend(p.chunks_exact(4).flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])),
                        0x90 => all.extend(p.chunks_exact(3).map(|t| [t[0], t[1], t[2]])),
                        0x98 => all.extend(p.windows(3).map(|t| [t[0], t[1], t[2]])),
                        0xA0 => all.extend((2..n).map(|k| [p[0], p[k - 1], p[k]])),
                        _ => {}
                    }
                    i += 3 + n * layout.size;
                }
                _ => i += 1,
            }
        }
        out.push((object, all));
    }
    Some(out)
}

/// How far the point `p` is from the triangle `t`.
fn from_triangle(p: Point, t: &[Point; 3]) -> f32 {
    let sub = |a: Point, b: Point| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: Point, b: Point| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let long = |a: Point| dot(a, a).sqrt();
    let on = |a: Point, d: Point, t: f32| [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];
    let (ab, ac, ap) = (sub(t[1], t[0]), sub(t[2], t[0]), sub(p, t[0]));
    let (aa, bb, cc, da, dc) = (dot(ab, ab), dot(ab, ac), dot(ac, ac), dot(ap, ab), dot(ap, ac));
    let whole = aa * cc - bb * bb;
    if whole > 1e-6 {
        let (v, w) = ((cc * da - bb * dc) / whole, (aa * dc - bb * da) / whole);
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            return long(sub(p, on(on(t[0], ab, v), ac, w)));
        }
    }
    // (Beside it: from the nearest of its sides.)
    (0..3)
        .map(|k| {
            let (a, d) = (t[k], sub(t[(k + 1) % 3], t[k]));
            let len = dot(d, d);
            let at = if len > 0.0 { (dot(sub(p, a), d) / len).clamp(0.0, 1.0) } else { 0.0 };
            long(sub(p, on(a, d, at)))
        })
        .fold(f32::INFINITY, f32::min)
}

/// How far from the ground something may be and still be the stage's, not scenery: five times a fighter's height.
const AROUND: f32 = 100.0;
/// How far down what is under the ground is still the stage's (its rock, its pillars).
const UNDER: [f32; 3] = [0.0, 80.0, 160.0];
/// At least this much of the ground has to have something of the stage at it once the scenery is gone. (An animation can put
/// a model somewhere else than where it is at rest.)
const SEEN: f32 = 0.5;

/// What a model of a skin's says of itself, where the file has the place of the maker's own file, which the game never
/// reads. The plugin goes by it (potato.cpp): it is the stage's, only scenery, or has objects of both.
const STAGE: [u8; 4] = *b"POTs";
const SCENERY: [u8; 4] = *b"POTh";
const BOTH: [u8; 4] = *b"POTo";
/// And an object of one with both, in its flags: it is scenery.
const SCENERY_OBJECT: u8 = 0x80;

/// Points all along the `lines` of a stage's ground, and under it.
fn along(lines: &[Line]) -> Vec<Point> {
    let mut out = Vec::new();
    for l in lines {
        let (dx, dy) = (l.to.0 - l.from.0, l.to.1 - l.from.1);
        let steps = ((dx.hypot(dy) / 16.0) as usize).clamp(1, 100);
        out.extend((0..=steps).map(|k| k as f32 / steps as f32).map(|t| [l.from.0 + dx * t, l.from.1 + dy * t, 0.0]));
    }
    out
}

/// Whether one of `triangles` is nearer than `most` to the point `p`.
fn is_near(triangles: &[[Point; 3]], p: Point, most: f32) -> bool {
    let beside = |t: &[Point; 3], k: usize| t.iter().all(|c| c[k] < p[k] - most) || t.iter().all(|c| c[k] > p[k] + most);
    triangles.iter().any(|t| !(0..3).any(|k| beside(t, k)) && from_triangle(p, t) < most)
}

/// An object in a model file, and whether it is only scenery.
struct Object {
    /// Its model, and it.
    model: usize,
    at: usize,
    triangles: Vec<[Point; 3]>,
    scenery: bool,
}

/// Where the MDL0 at `model` has room for a mark. (Files that aren't laid out as they all are get none.)
fn mark_at(b: &[u8], model: usize) -> Option<usize> {
    let info = if i32_at(b, model + 8)? >= 10 { 0x4C } else { 0x40 };
    i32_at(b, model + info + 0x18)?;
    (i32_at(b, model + info)? == 0x40 && i32_at(b, model + info + 4)? == -(info as i32)).then_some(model + info + 0x18)
}

/// Marks which of the models and objects in `files` (model files, unpacked) are only scenery on a stage with the ground
/// `lines`. Answers which files have marks now.
fn mark(files: &mut [Vec<u8>], lines: &[Line]) -> Vec<bool> {
    let ground = along(lines);
    let mut all: Vec<Vec<Object>> = Vec::new();
    for b in files.iter() {
        let mut own = Vec::new();
        for model in models_of(b).unwrap_or_default() {
            // (What isn't understood is the stage's.)
            for (at, triangles) in triangles(b, model).unwrap_or_default() {
                let near = |p: &Point| UNDER.iter().any(|down| is_near(&triangles, [p[0], p[1] - down, p[2]], AROUND));
                let scenery = !triangles.is_empty() && !ground.iter().any(near);
                own.push(Object { model, at, triangles, scenery });
            }
        }
        all.push(own);
    }
    let stays = |p: &&Point| all.iter().flatten().any(|o| !o.scenery && is_near(&o.triangles, **p, 15.0));
    let holds = ground.iter().filter(stays).count() as f32 >= SEEN * ground.len() as f32;
    let mut out = Vec::new();
    for (b, own) in files.iter_mut().zip(&all) {
        let mut marked = false;
        for model in models_of(b).unwrap_or_default() {
            let Some(at) = mark_at(b, model) else { continue };
            let objects = || own.iter().filter(|o| o.model == model);
            let behind = objects().filter(|o| o.scenery).count();
            let mark = match behind {
                0 => STAGE,
                _ if !holds => STAGE,
                n if n == objects().count() => SCENERY,
                _ => BOTH,
            };
            b[at..at + 4].copy_from_slice(&mark);
            if mark == BOTH {
                objects().filter(|o| o.scenery).for_each(|o| b[o.at + 0x34] |= SCENERY_OBJECT);
            }
            marked = true;
        }
        out.push(marked);
    }
    out
}

/// The stage's file `bytes` with marks for Potato Mode, or as it is when there is nothing to mark.
pub fn marked(bytes: Vec<u8>) -> Vec<u8> {
    let Some(mut file) = StageFile::read(&bytes) else { return bytes };
    let entries = &file.stage.entries;
    // (Positions have nothing to see, and get no marks.)
    let seen: Vec<usize> = (0..entries.len()).filter(|i| entries[*i].kind == MODEL && (entries[*i].index == TRAINER || is_seen(&entries[*i], &entries[*i])) && !entries[*i].data.is_empty()).collect();
    let mut files: Vec<Vec<u8>> = seen.iter().map(|i| entries[*i].unpacked().map_or_else(Vec::new, |b| b.to_vec())).collect();
    let models: Vec<Models> = files.iter().filter_map(|b| Models::read(b)).collect();
    let lines = collision::read(&file.stage).at_rest(|b, p| models.iter().find_map(|m| m.place(&b.model, &b.bone, p)));
    let marks = mark(&mut files, &lines);
    if !marks.contains(&true) {
        return bytes;
    }
    for ((i, own), _) in seen.into_iter().zip(files).zip(marks).filter(|(_, marked)| *marked) {
        let was = &mut file.stage.entries[i].data;
        // (One that was packed by itself stays so: there may be no room for more.)
        *was = if was.starts_with(b"bres") { own.into() } else { compress_lz77(&own, true).into() };
    }
    file.with(&file.stage, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{entry, simple, squares, stage};

    /// The marks on a stage with a ground of 60 to each side and models of `looks`: each one's, and which objects have one.
    fn marks(looks: &[&[(f32, f32, f32)]]) -> Vec<(String, Vec<bool>)> {
        let mut all = simple(60.0, 20.0, 80, "Mine");
        all[2].data = squares("StgMine", looks[0]).into();
        all.extend(looks[1..].iter().zip(5..).map(|(of, at)| entry(MODEL, at, squares("StgMore", of))));
        let out = StageFile::read(&marked(stage(all))).unwrap().stage;
        let one = |at: i16| {
            let b = out.find((MODEL, at)).unwrap().unpacked().unwrap();
            let model = models_of(&b).unwrap()[0];
            let mark = mark_at(&b, model).unwrap();
            let own = listed(&b, model, 10).unwrap().iter().map(|o| b[o + 0x34] & SCENERY_OBJECT != 0).collect();
            (String::from_utf8_lossy(&b[mark..mark + 4]).into_owned(), own)
        };
        [1].into_iter().chain(5..4 + looks.len() as i16).map(one).collect()
    }

    /// The stage itself, a wall right behind the ground's edge.
    const BODY: (f32, f32, f32) = (60.0, -60.0, -5.0);

    #[test]
    fn what_is_far_from_the_ground_is_scenery() {
        let is = |of: &str, own: &[bool]| (of.to_owned(), own.to_vec());
        // A sky behind it, and a sky and the stage in one model (bug report #1058).
        assert_eq!(marks(&[&[BODY], &[(4000.0, 0.0, -3000.0)]]), [is("POTs", &[false]), is("POTh", &[false])]);
        assert_eq!(marks(&[&[BODY, (4000.0, 0.0, -3000.0)]]), [is("POTo", &[false, true])]);
        // Near it, or right under it, is the stage's.
        assert_eq!(marks(&[&[BODY, (50.0, 0.0, -90.0), (20.0, -200.0, 0.0)]]), [is("POTs", &[false; 3])]);
    }

    #[test]
    fn a_stage_that_would_be_gone_has_no_scenery() {
        // (Its animation puts it where it is seen.)
        assert_eq!(marks(&[&[(60.0, 900.0, 0.0)], &[(4000.0, 0.0, -3000.0)]]).iter().map(|m| m.0.as_str()).collect::<Vec<_>>(), ["POTs", "POTs"]);
    }

    #[test]
    fn a_file_with_nothing_to_mark_stays_as_it_is_and_a_broken_one_breaks_nothing() {
        let plain = stage(simple(60.0, 20.0, 2, "Mine"));
        assert_eq!(marked(plain.clone()), plain);
        assert_eq!(marked(b"no stage".to_vec()), b"no stage");
        let whole = squares("StgMine", &[BODY, (4000.0, 0.0, -3000.0)]);
        let ground = [Line { floor: true, thin: false, from: (-60.0, 0.0), to: (60.0, 0.0), bound: None, loose: None }];
        for n in 0..whole.len() {
            mark(&mut [whole[..n].to_vec()], &ground);
            let mut b = whole.clone();
            b[n] ^= 0xFF;
            mark(&mut [b], &ground);
        }
    }
}
