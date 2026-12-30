//! The lights and fogs of a stage's scene (SCN0), as they are at its first frame.

use crate::bytes::Bytes;
use crate::vec3::{vec3, Vec3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// Where it comes from (a direction), or where it is.
    pub from: Vec3,
    pub is_far: bool,
    pub colour: [f32; 3],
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

fn light(b: Bytes, at: i64) -> Light {
    let flags = b.u16(at + 0x1C);
    let point = |from: i64, bit: i32| vec3(number(b, at + from, flags & bit != 0), number(b, at + from + 4, flags & (bit << 1) != 0), number(b, at + from + 8, flags & (bit << 2) != 0));
    let (start, end) = (point(0x24, 0x8), point(0x34, 0x100));
    let is_far = b.u16(at + 0x1E) & 3 == 1;
    Light { from: if is_far { (start - end).unit() } else { start }, is_far, colour: colour(b, at + 0x30, flags & 0x40 != 0) }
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
            let named = |of: &[(&[u8], i64)], field: i64| {
                let name = b.offset(at + field);
                of.iter().find(|(n, _)| name != 0 && !n.is_empty() && *n == b.text(at + name)).map(|(_, at)| *at)
            };
            Lights {
                ambient: named(&ambient, 0x14).map(|a| colour(b, a + 0x18, b.u8(a + 0x14) & 0x80 != 0)),
                all: (0..8).filter_map(|i| named(&lights, 0x1C + 4 * i)).map(|l| light(b, l)).collect(),
            }
        };
        let fog = |(_, at): (&[u8], i64)| {
            let flags = b.u8(at + 0x14);
            Fog { is_there: b.i32(at + 0x18) != 0, start: number(b, at + 0x1C, flags & 0x20 != 0), end: number(b, at + 0x20, flags & 0x40 != 0), colour: colour(b, at + 0x24, flags & 0x80 != 0) }
        };
        Scene { sets: entries(b"LightSet").into_iter().map(set).collect(), fogs: entries(b"Fogs").into_iter().map(fog).collect() }
    }
}
