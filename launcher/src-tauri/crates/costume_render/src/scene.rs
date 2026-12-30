//! The lights and fogs of a stage's scene (SCN0), as they are at its first frame.

use crate::bytes::Bytes;
use crate::simd::max;
use crate::vec3::{vec3, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// Where it comes from (a direction), or where it is.
    pub from: Vec3,
    pub is_far: bool,
    pub colour: [f32; 3],
    /// How it fades with the distance: one part in `[0] + [1] * distance + [2] * distance^2`.
    pub fades: [f32; 3],
    /// Of a cone of light: the way it points, and how bright it is `[0] + [1] * cos + [2] * cos^2` off its middle.
    pub cone: Option<(Vec3, [f32; 3])>,
}

impl Light {
    /// How bright it is on a surface at `place` that faces `normal`.
    pub fn on(&self, place: Vec3, normal: Vec3) -> f32 {
        if self.is_far {
            return max(normal.dot(self.from), 0.0);
        }
        let way = self.from - place;
        let (to_it, distance) = (way.unit(), way.dot(way).sqrt());
        let cone = self.cone.map_or(1.0, |(points, c)| {
            let cos = max(-to_it.dot(points), 0.0);
            max(c[0] + c[1] * cos + c[2] * cos * cos, 0.0)
        });
        max(normal.dot(to_it), 0.0) * cone / max(self.fades[0] + self.fades[1] * distance + self.fades[2] * distance * distance, 0.001)
    }
}

/// The lights of some materials.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lights {
    /// From all around.
    pub ambient: Option<[f32; 3]>,
    pub all: Vec<Light>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub is_there: bool,
    pub kind: i32,
    pub start: f32,
    pub end: f32,
    pub colour: [f32; 3],
}

#[derive(Debug, Default)]
pub struct Scene {
    pub sets: Vec<Lights>,
    pub fogs: Vec<Fog>,
}

/// A number of an entry: written there (`fixed`), or the first of its key frames.
fn number(b: Bytes, at: i64, fixed: bool) -> f32 {
    if fixed { b.f32(at) } else { b.f32(at + b.offset(at) + 8 + 8) }
}

fn colour(b: Bytes, at: i64, fixed: bool) -> [f32; 3] {
    let at = if fixed { at } else { at + b.offset(at) };
    [0, 1, 2].map(|i| b.u8(at + i) as f32 / 255.0)
}

/// As the console's own library has them, by how steep it is.
fn fades(b: Bytes, at: i64) -> [f32; 3] {
    let (kind, distance, bright) = (b.i32(at + 0x40), b.f32(at + 0x44), b.f32(at + 0x48));
    if distance <= 0.0 || bright <= 0.0 || bright >= 1.0 {
        return [1.0, 0.0, 0.0];
    }
    let (once, twice) = ((1.0 - bright) / (bright * distance), (1.0 - bright) / (bright * distance * distance));
    match kind {
        1 => [1.0, once, 0.0],
        2 => [1.0, once / 2.0, twice / 2.0],
        3 => [1.0, 0.0, twice],
        _ => [1.0, 0.0, 0.0],
    }
}

fn cone(b: Bytes, at: i64) -> Option<[f32; 3]> {
    let angle = b.f32(at + 0x50);
    if !(0.1..=90.0).contains(&angle) {
        return None;
    }
    let cos = angle.to_radians().cos();
    let (rest, square) = (1.0 - cos, (1.0 - cos) * (1.0 - cos));
    match b.i32(at + 0x4C) {
        1 => Some([-1000.0 * cos, 1000.0, 0.0]),
        2 => Some([-cos / rest, 1.0 / rest, 0.0]),
        3 => Some([0.0, -cos / rest, 1.0 / rest]),
        4 => Some([cos * (cos - 2.0) / square, 2.0 / square, -1.0 / square]),
        5 => Some([-4.0 * cos / square, 4.0 * (1.0 + cos) / square, -4.0 / square]),
        6 => Some([1.0 - 2.0 * cos * cos / square, 4.0 * cos / square, -2.0 / square]),
        _ => None,
    }
}

/// `None`: it is switched off, or not for colours.
fn light(b: Bytes, at: i64) -> Option<Light> {
    let (flags, usage) = (b.u16(at + 0x1C), b.u16(at + 0x1E));
    let is_off = flags & 0x80 != 0 && usage & 4 == 0;
    if is_off || usage & 0x10 == 0 {
        return None;
    }
    let point = |from: i64, bit: i32| vec3(number(b, at + from, flags & bit != 0), number(b, at + from + 4, flags & (bit << 1) != 0), number(b, at + from + 8, flags & (bit << 2) != 0));
    let (start, end) = (point(0x24, 0x8), point(0x34, 0x100));
    let is_far = usage & 3 == 1;
    let cone = if usage & 3 == 2 { cone(b, at).map(|c| ((end - start).unit(), c)) } else { None };
    let fades = if is_far { [1.0, 0.0, 0.0] } else { fades(b, at) };
    Some(Light { from: if is_far { (start - end).unit() } else { start }, is_far, colour: colour(b, at + 0x30, flags & 0x40 != 0), fades, cone })
}

impl Scene {
    /// The first scene of the BRRES files `resources`.
    pub fn read(resources: &[&[u8]]) -> Scene {
        for b in resources.iter().map(|r| Bytes(r)) {
            let root = i64::from(b.u16(12)) + 8;
            let mut all = b.group(root).flat_map(|(_, group)| b.group(group)).map(|(_, at)| at);
            if let Some(at) = all.find(|&at| b.has_tag(at, b"SCN0")) {
                return Scene::read_one(b, at);
            }
        }
        Scene::default()
    }

    fn read_one(b: Bytes, scene: i64) -> Scene {
        let folders: Vec<(&[u8], i64)> = b.group(scene + b.offset(scene + 0x10)).collect();
        let entries = |name: &[u8]| -> Vec<(&[u8], i64)> { folders.iter().filter(|(n, _)| n.starts_with(name)).flat_map(|(_, g)| b.group(*g)).collect() };
        let (lights, ambient) = (entries(b"Lights"), entries(b"AmbLights"));
        let set = |(_, at): (&[u8], i64)| {
            // (`from`: where the way to the name is counted from.)
            let named = |of: &[(&[u8], i64)], from: i64, field: i64| {
                let name = b.offset(from + field);
                of.iter().find(|(n, _)| name != 0 && !n.is_empty() && *n == b.text(from + name)).map(|(_, at)| *at)
            };
            Lights {
                ambient: named(&ambient, at, 0x14).map(|a| colour(b, a + 0x18, b.u8(a + 0x14) & 0x80 != 0)),
                all: (0..8).filter_map(|i| named(&lights, at + 0x1C, 4 * i)).filter_map(|l| light(b, l)).collect(),
            }
        };
        let fog = |(_, at): (&[u8], i64)| {
            let flags = b.u8(at + 0x14);
            let (kind, start, end) = (b.i32(at + 0x18), number(b, at + 0x1C, flags & 0x20 != 0), number(b, at + 0x20, flags & 0x40 != 0));
            // (One that ends where it starts is none to the console.)
            Fog { is_there: kind != 0 && end > start, kind, start, end, colour: colour(b, at + 0x24, flags & 0x80 != 0) }
        };
        Scene { sets: entries(b"LightSet").into_iter().map(set).collect(), fogs: entries(b"Fogs").into_iter().map(fog).collect() }
    }
}
