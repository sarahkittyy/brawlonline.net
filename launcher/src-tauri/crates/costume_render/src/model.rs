//! A costume's models (MDL0): bones, materials and parts, their triangles as the game draws them.

use crate::bytes::Bytes;
use crate::material::Material;
use crate::texture::widen;
use crate::vec3::{Matrix, Vec3};
use std::collections::HashMap;

const MAX_NODES: i32 = 65536;
const MAX_PARTS: usize = 1024;
/// Far more than a costume the game can load has.
const MAX_TRIANGLES: usize = 200_000;
/// Lists of positions, normals, colours or texture coordinates: a fighter has a few for each part.
const MAX_ARRAYS: usize = 1024;
/// Commands of one draw list.
const MAX_COMMANDS: usize = 20_000;

/// A point's texture coordinates; the last three are the colour painted on it.
pub const UV_SLOTS: usize = 16;
pub const DYE_SLOT: usize = 13;

pub struct Bone<'a> {
    pub name: &'a [u8],
    pub index: i32,
    pub parent: Option<usize>,
    pub visible: bool,
    /// Where it was when the model was made, which the points go by.
    pub bind: Matrix,
    /// Its place on its parent, which the game puts it at.
    pub place: Vec3,
    pub scale: [f32; 3],
    /// About each axis, in degrees.
    pub turned: [f32; 3],
}

#[derive(Clone, Copy, Default)]
pub struct Point {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: [f32; UV_SLOTS],
    /// Of the colour painted on it.
    pub alpha: f32,
    pub node: i32,
}

pub struct Part {
    pub material: usize,
    pub bone: usize,
    /// In the list of what is drawn after all that is solid.
    pub late: bool,
    /// Its points have colours.
    pub has_colours: bool,
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
}

/// What a point hangs from: one bone, or several and how much of each.
pub enum Node<'m> {
    Bone(usize),
    Blend(&'m [(Option<usize>, f32)]),
    None,
}

pub struct Model<'a> {
    pub name: &'a [u8],
    pub bones: Vec<Bone<'a>>,
    pub materials: Vec<Material<'a>>,
    pub parts: Vec<Part>,
    pub triangle_count: usize,
    node_bone: Vec<Option<usize>>,
    node_blend: HashMap<i32, Vec<(Option<usize>, f32)>>,
}

/// Numbers in rows of `width`.
struct Rows {
    width: usize,
    values: Vec<f32>,
}

impl Rows {
    fn row(&self, i: i32) -> Option<&[f32]> {
        let from = usize::try_from(i).ok()? * self.width;
        self.values.get(from..from + self.width)
    }
    fn vec3(&self, i: i32) -> Option<Vec3> {
        self.row(i).map(|r| Vec3 { x: r[0], y: r[1], z: r[2] })
    }
}

#[derive(Default)]
struct Arrays {
    positions: Vec<Rows>,
    normals: Vec<Rows>,
    uvs: Vec<Rows>,
    colours: Vec<Rows>,
}

fn array(all: &[Rows], i: i32) -> Option<&Rows> {
    usize::try_from(i).ok().and_then(|i| all.get(i))
}

/// How many of `count` rows the file has.
fn rows_in(b: Bytes, data: i64, stride: i64, count: i32) -> usize {
    let left = (b.0.len() as i64 - data).max(0);
    (left / stride.max(1) + 1).min(i64::from(count)) as usize
}

fn read_arrays(b: Bytes, group: Option<i64>, width: usize) -> Vec<Rows> {
    let read = |(_, at): (&[u8], i64)| {
        let (data, format, stride) = (at + b.offset(at + 8), b.i32(at + 0x18), i64::from(b.u8(at + 0x1D)));
        let size = match format {
            ..2 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        let unit = if format == 4 { 1.0 } else { 1.0 / (1u32 << (b.u8(at + 0x1C) & 31)) as f32 };
        let count = rows_in(b, data, stride, b.u16(at + 0x1E));
        let mut values = vec![0.0; count * width];
        for (row, to) in (0i64..).zip(values.chunks_exact_mut(width)) {
            for (k, v) in (0..stride / size).zip(to) {
                let p = data + row * stride + k * size;
                *v = unit
                    * match format {
                        0 => b.u8(p) as f32,
                        1 => f32::from(b.u8(p) as u8 as i8),
                        2 => b.u16(p) as f32,
                        3 => b.i16(p) as f32,
                        _ => b.f32(p),
                    };
            }
        }
        Rows { width, values }
    };
    group.into_iter().flat_map(|g| b.group(g)).take(MAX_ARRAYS).map(read).collect()
}

fn read_colours(b: Bytes, group: Option<i64>) -> Vec<Rows> {
    let read = |(_, at): (&[u8], i64)| {
        let (data, format, stride) = (at + b.offset(at + 8), b.i32(at + 0x18), i64::from(b.u8(at + 0x1C)));
        let values = (0..rows_in(b, data, stride, b.u16(at + 0x1E)) as i64).flat_map(|row| {
            let p = data + row * stride;
            let v = b.u16(p);
            match format {
                0 => [widen(v >> 11, 5), widen(v >> 5 & 63, 6), widen(v & 31, 5), 255],
                3 => [12, 8, 4, 0].map(|shift| widen(v >> shift & 15, 4)),
                4 => [18, 12, 6, 0].map(|shift| widen((v << 8 | b.u8(p + 2)) >> shift & 63, 6)),
                _ => [0, 1, 2, 3].map(|k| if format == 5 || k < 3 { b.u8(p + k) as u8 } else { 255 }),
            }
        });
        Rows { width: 4, values: values.map(|c| f32::from(c) / 255.0).collect() }
    };
    group.into_iter().flat_map(|g| b.group(g)).take(MAX_ARRAYS).map(read).collect()
}

/// The triangles of a primitive of the graphics chip's.
fn add_primitive(kind: i32, id: &[u32], out: &mut Vec<[u32; 3]>) {
    let mut add = |t: [u32; 3]| {
        if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] {
            out.push(t);
        }
    };
    match kind {
        0x80 => id.chunks_exact(4).for_each(|q| {
            add([q[0], q[1], q[2]]);
            add([q[0], q[2], q[3]]);
        }),
        0x90 => id.chunks_exact(3).for_each(|t| add([t[0], t[1], t[2]])),
        0x98 => id.windows(3).enumerate().for_each(|(i, t)| add(if i % 2 == 0 { [t[0], t[1], t[2]] } else { [t[1], t[0], t[2]] })),
        0xA0 => (2..id.len()).for_each(|i| add([id[0], id[i - 1], id[i]])),
        _ => {}
    }
}

/// An index of a point, one byte or two; -1: it has none.
fn read_index(b: Bytes, at: &mut i64, kind: i32) -> i32 {
    match kind & 3 {
        2 => {
            *at += 1;
            b.u8(*at - 1)
        }
        3 => {
            *at += 2;
            b.u16(*at - 2)
        }
        _ => -1,
    }
}

fn read_part(b: Bytes, at: i64, part: &mut Part, arrays: &Arrays) {
    let (only_node, layout, uv_layout) = (b.i32(at + 8), b.i32(at + 12), b.i32(at + 16));
    let mut p = at + 0x24 + b.offset(at + 0x2C);
    let end = (p + b.offset(at + 0x28)).min(b.0.len() as i64);
    if p < 0 {
        return;
    }
    let positions = array(&arrays.positions, b.i16(at + 0x48));
    let normals = array(&arrays.normals, b.i16(at + 0x4A));
    let uvs: Vec<Option<&Rows>> = (0..8)
        .map(|k| (uv_layout >> (2 * k) & 3, b.i16(at + 0x50 + 2 * i64::from(k))))
        .take_while(|(kind, set)| *kind != 0 && *set >= 0)
        .map(|(_, set)| array(&arrays.uvs, set))
        .collect();
    // (With more than six textures there is no room for them.)
    let colours = array(&arrays.colours, b.i16(at + 0x4C)).filter(|_| uvs.len() <= 6);

    part.has_colours = colours.is_some();

    let mut slots = [0i32; 16];
    let mut made: HashMap<[i32; 12], u32> = HashMap::new();
    let mut ids = Vec::new();
    while p < end && part.triangles.len() < MAX_TRIANGLES {
        let command = b.u8(p);
        match command {
            0 => p += 1,
            0x20 => {
                slots[((b.u16(p + 3) & 0xFFF) / 12 % 16) as usize] = b.u16(p + 1);
                p += 5;
            }
            0x28 | 0x30 | 0x38 | 0x61 => p += 5,
            0x08 => p += 6,
            0x10 => p += 5 + 4 * (i64::from(b.u16(p + 1)) + 1),
            ..0x80 => break,
            _ => {
                let count = b.u16(p + 1);
                p += 3;
                ids.clear();
                for _ in 0..count {
                    let mut node = only_node;
                    if layout & 1 == 1 {
                        node = slots[(b.u8(p) / 3 % 16) as usize];
                        p += 1;
                    }
                    p += i64::from((layout >> 1 & 0xFF).count_ones());
                    let position = read_index(b, &mut p, layout >> 9);
                    let normal = read_index(b, &mut p, layout >> 11);
                    let colour = read_index(b, &mut p, layout >> 13);
                    read_index(b, &mut p, layout >> 15);
                    let uv: [i32; 8] = std::array::from_fn(|k| read_index(b, &mut p, uv_layout >> (2 * k)));
                    if p > end {
                        return;
                    }
                    let mut key = [position, normal, node, if colours.is_some() { colour } else { -1 }, 0, 0, 0, 0, 0, 0, 0, 0];
                    key[4..4 + uvs.len()].copy_from_slice(&uv[..uvs.len()]);
                    ids.push(*made.entry(key).or_insert_with(|| {
                        let mut point = Point { node, ..Point::default() };
                        point.position = positions.and_then(|a| a.vec3(position)).unwrap_or_default();
                        point.normal = normals.and_then(|a| a.vec3(normal)).unwrap_or_default();
                        for (k, set) in uvs.iter().enumerate() {
                            if let Some(row) = set.and_then(|s| s.row(uv[k])) {
                                point.uv[2 * k..2 * k + 2].copy_from_slice(row);
                            }
                        }
                        let painted = colours.and_then(|c| c.row(colour)).unwrap_or(&[0.5, 0.5, 0.5, 1.0]);
                        point.uv[DYE_SLOT..].copy_from_slice(&painted[..3]);
                        point.alpha = painted[3];
                        part.points.push(point);
                        part.points.len() as u32 - 1
                    }));
                }
                add_primitive(command & 0xF8, &ids, &mut part.triangles);
            }
        }
    }
}

fn read_bones<'a>(b: Bytes<'a>, group: i64) -> Vec<Bone<'a>> {
    let mut at = Vec::new();
    b.group(group)
        .map(|(name, bone)| {
            let up = b.offset(bone + 0x5C);
            let parent = if up == 0 { None } else { at.iter().rposition(|&other| other == bone + up) };
            at.push(bone);
            Bone {
                name,
                index: b.i32(bone + 12),
                parent,
                visible: b.i32(bone + 20) >> 8 & 1 == 1,
                bind: std::array::from_fn(|k| b.f32(bone + 0x70 + 4 * k as i64)),
                place: Vec3 { x: b.f32(bone + 0x38), y: b.f32(bone + 0x3C), z: b.f32(bone + 0x40) },
                scale: [0x20, 0x24, 0x28].map(|k| b.f32(bone + k)),
                turned: [0x2C, 0x30, 0x34].map(|k| b.f32(bone + k)),
            }
        })
        .collect()
}

impl<'a> Model<'a> {
    pub fn empty() -> Model<'a> {
        Model { name: &[], bones: Vec::new(), materials: Vec::new(), parts: Vec::new(), triangle_count: 0, node_bone: Vec::new(), node_blend: HashMap::new() }
    }

    pub fn read(b: Bytes<'a>, at: i64) -> Option<Model<'a>> {
        let version = b.i32(at + 8);
        // (Newer files have two more sections in the middle.)
        let newer = version >= 10;
        let (section_count, more) = if newer { (14, 2) } else { (11, 0) };
        let section = |i: i64| Some(b.offset(at + 16 + 4 * i)).filter(|&o| o != 0).map(|o| at + o);
        let (lists, bones) = (section(0)?, section(1)?);
        let header = at + 16 + 4 * section_count + 4;
        let links = header + b.offset(header + 0x24);
        let node_count = b.i32(links);
        if !(0..=MAX_NODES).contains(&node_count) {
            return None;
        }
        let bones = read_bones(b, bones);
        let node_bone = (0..i64::from(node_count)).map(|i| usize::try_from(b.i32(links + 4 + 4 * i)).ok().filter(|&n| n < bones.len())).collect();
        let materials = section(6 + more).into_iter().flat_map(|g| b.group(g)).map(|(name, p)| Material::read(b, p, version, name)).collect();
        let arrays = Arrays {
            positions: read_arrays(b, section(2), 3),
            normals: read_arrays(b, section(3), 3),
            colours: read_colours(b, section(4)),
            uvs: read_arrays(b, section(5), 2),
        };
        let mut m = Model { bones, materials, node_bone, ..Model::empty() };
        m.read_draw_lists(b, lists, section(8 + more), &arrays);
        Some(m)
    }

    /// What the game does to a fighter's model.
    pub fn as_fighter(&mut self) {
        self.drop_root_scale();
        for m in self.materials.iter_mut().filter(|m| !m.stages.is_empty()) {
            // (The game fills these in while playing.)
            m.constants[..8].fill(0.0);
        }
    }

    /// The lists that say which parts are drawn with which material, and how bones mix.
    fn read_draw_lists(&mut self, b: Bytes, lists: i64, objects: Option<i64>, arrays: &Arrays) {
        let object_count = objects.map_or(0, |o| b.group_count(o));
        for (list, mut p) in b.group(lists) {
            for _ in 0..MAX_COMMANDS {
                match b.u8(p) {
                    1 => break,
                    2 | 5 | 6 => p += 5,
                    3 => {
                        let count = i64::from(b.u8(p + 3));
                        let bones = (0..count).map(|i| {
                            let node = b.u16(p + 4 + 6 * i) as usize;
                            (self.node_bone.get(node).copied().flatten(), b.f32(p + 6 + 6 * i))
                        });
                        self.node_blend.insert(b.u16(p + 1), bones.collect());
                        p += 4 + 6 * count;
                    }
                    4 => {
                        let (material, object) = (b.u16(p + 1) as usize, i64::from(b.u16(p + 3)));
                        let room = self.parts.len() < MAX_PARTS && self.triangle_count < MAX_TRIANGLES;
                        if let (Some(objects), Some(m), true, true) = (objects, self.materials.get_mut(material), object < object_count, room) {
                            m.draw_order = b.u8(p + 7);
                            let mut part = Part { material, bone: b.u16(p + 5) as usize, late: list == b"DrawXlu", has_colours: false, points: Vec::new(), triangles: Vec::new() };
                            read_part(b, b.group_entry(objects, object).1, &mut part, arrays);
                            self.triangle_count += part.triangles.len();
                            self.parts.push(part);
                        }
                        p += 8;
                    }
                    _ => p += 1,
                }
            }
        }
    }

    /// Exporters sometimes leave a unit change on the first bone, and the game sets that bone itself.
    fn drop_root_scale(&mut self) {
        let Some(root) = self.bones.first().map(|b| b.bind) else { return };
        let size = (root[0] * root[0] + root[4] * root[4] + root[8] * root[8]).sqrt();
        if size.is_nan() || size <= 1e-3 || (size - 1.0).abs() < 0.01 {
            return;
        }
        for bone in &mut self.bones {
            bone.bind.iter_mut().for_each(|v| *v /= size);
        }
        let mut parts = std::mem::take(&mut self.parts);
        for point in parts.iter_mut().flat_map(|p| &mut p.points) {
            if !matches!(self.node(point.node), Node::Bone(_)) {
                point.position = point.position * (1.0 / size);
            }
        }
        self.parts = parts;
    }

    pub fn node(&self, node: i32) -> Node<'_> {
        if let Some(bone) = usize::try_from(node).ok().and_then(|n| *self.node_bone.get(n)?) {
            return Node::Bone(bone);
        }
        self.node_blend.get(&node).map_or(Node::None, |blend| Node::Blend(blend))
    }

    pub fn find_bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().rposition(|b| b.name == name.as_bytes())
    }
}
