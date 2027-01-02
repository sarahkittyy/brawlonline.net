//! Reads the model of a Melee costume file (`Pl<Fighter><Colour>.dat`): joints, and the parts that hang from them.
//! The file is a stranger's: every read is bounded, every walk has a most.

use super::maths::{Mat, Vec3};
use std::collections::{HashMap, HashSet};

pub type Result<T> = std::result::Result<T, String>;

const MAX_JOINTS: usize = 512;
/// The joint of Jigglypuff her hat is on.
const HAT_ON: usize = 6;
const MAX_PARTS: usize = 2048;
const MAX_MESHES: usize = 4096;
const MAX_LAYERS: usize = 8;
const MAX_TRIANGLES: usize = 120_000;
const MAX_WEIGHTS: usize = 32;

fn damaged() -> String {
    "The Melee costume is damaged.".into()
}

pub struct Dat<'a> {
    data: &'a [u8],
    /// Where the file says there is a pointer; any other place is a number.
    pointers: HashSet<u32>,
    pub roots: Vec<(String, usize)>,
}

impl<'a> Dat<'a> {
    pub fn open(file: &'a [u8]) -> Result<Dat<'a>> {
        let word = |at: usize| file.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(damaged);
        let (size, pointers, roots, others) = (word(4)? as usize, word(8)? as usize, word(12)? as usize, word(16)? as usize);
        if pointers > file.len() / 4 || roots > 64 || others > 64 {
            return Err(damaged());
        }
        let data = file.get(32..32usize.checked_add(size).ok_or_else(damaged)?).ok_or_else(damaged)?;
        let table = 32 + size;
        let list = table + 4 * pointers;
        let names = list + 8 * (roots + others);
        let pointers = (0..pointers).map(|i| word(table + 4 * i)).collect::<Result<_>>()?;
        let roots = (0..roots)
            .map(|i| {
                let (at, name) = (word(list + 8 * i)? as usize, names + word(list + 8 * i + 4)? as usize);
                let name = file.get(name..).ok_or_else(damaged)?;
                let end = name.iter().take(128).position(|&b| b == 0).ok_or_else(damaged)?;
                Ok((String::from_utf8_lossy(&name[..end]).into_owned(), at))
            })
            .collect::<Result<_>>()?;
        Ok(Dat { data, pointers, roots })
    }

    fn bytes(&self, at: usize, count: usize) -> Result<&'a [u8]> {
        self.data.get(at..at.checked_add(count).ok_or_else(damaged)?).ok_or_else(damaged)
    }
    fn u8(&self, at: usize) -> Result<u8> {
        Ok(self.bytes(at, 1)?[0])
    }
    fn u16(&self, at: usize) -> Result<u16> {
        let b = self.bytes(at, 2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&self, at: usize) -> Result<u32> {
        let b = self.bytes(at, 4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&self, at: usize) -> Result<f32> {
        let v = f32::from_bits(self.u32(at)?);
        if v.is_finite() { Ok(v) } else { Err(damaged()) }
    }
    fn vec3(&self, at: usize) -> Result<Vec3> {
        Ok([self.f32(at)?, self.f32(at + 4)?, self.f32(at + 8)?])
    }
    fn pointer(&self, at: usize) -> Result<Option<usize>> {
        Ok(if self.pointers.contains(&(at as u32)) { Some(self.u32(at)? as usize) } else { None })
    }
}

pub struct Joint {
    pub parent: Option<usize>,
    /// Where it stands.
    pub world: Mat,
    /// From where it stood when the mesh was hung on it to its own axes.
    pub unbind: Mat,
}

/// A texture as the file has it: the Wii reads the same formats.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Texture {
    pub format: u32,
    pub width: u16,
    pub height: u16,
    pub at: usize,
    /// Format, where, and how many colours.
    pub palette: Option<(u32, usize, u16)>,
}

#[derive(Clone, Debug)]
pub struct Layer {
    pub texture: Texture,
    pub wrap: [u32; 2],
    pub repeat: [f32; 2],
    pub scale: [f32; 2],
    /// Radians, about the picture's corner.
    pub turn: f32,
    pub shift: [f32; 2],
    pub flags: u32,
    pub blending: f32,
    /// Which of the points' coordinates it goes by.
    pub source: u32,
}

impl Layer {
    /// Looked up by the direction of the surface, as a mirror is.
    pub fn reflects(&self) -> bool {
        self.flags & 15 != 0
    }
    pub fn colour_by(&self) -> u32 {
        self.flags >> 16 & 15
    }
    pub fn alpha_by(&self) -> u32 {
        self.flags >> 20 & 15
    }
    /// It is mixed with the colour before the light falls on it.
    pub fn is_lit(&self) -> bool {
        self.flags & 0x10 != 0 || self.flags & 0x1F0 == 0
    }
}

#[derive(Clone, Debug)]
pub struct Material {
    pub mode: u32,
    pub diffuse: [u8; 4],
    pub alpha: f32,
    /// How it is put on the screen (`GXSetBlendMode` and the rest), where the file says.
    pub pixels: Option<[u8; 12]>,
    pub layers: Vec<Layer>,
}

impl Material {
    /// One picture, lit.
    pub fn pictured(wrap: [u32; 2]) -> Material {
        const LIT: u32 = 1 << 2;
        let texture = Texture { format: 0, width: 0, height: 0, at: 0, palette: None };
        // (Mixed with the light, its alpha its own: see `Layer`.)
        let layer = Layer { texture, wrap, repeat: [1.0; 2], scale: [1.0; 2], turn: 0.0, shift: [0.0; 2], flags: 0x35_0010, blending: 1.0, source: 4 };
        Material { mode: LIT, diffuse: [255; 4], alpha: 1.0, pixels: None, layers: vec![layer] }
    }
}

#[derive(Clone)]
pub struct Point {
    pub uv: [[f32; 2]; 2],
    pub colour: [u8; 4],
    /// Each joint it hangs from: how much, and where it is and faces there (in the joint's own axes).
    pub hangs: Vec<(usize, f32)>,
    pub place: Vec3,
    pub normal: Vec3,
    /// `place` is where the point stood with the whole body, not in one joint's axes.
    pub blended: bool,
}

pub struct Part {
    /// Its number among the file's objects, which Melee shows and hides them by.
    pub number: usize,
    pub material: Material,
    /// As the graphics chip takes it: 0 both sides, 1 no fronts, 2 no backs.
    pub cull: u32,
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct Body {
    pub joints: Vec<Joint>,
    pub parts: Vec<Part>,
    /// Objects of the file, with those that couldn't be read.
    pub objects: usize,
    pub notes: Vec<String>,
}

/// Mr. Game & Watch's: each of his four costumes', and that of the line around him.
pub type FlatColours = ([[u8; 4]; 4], [u8; 4]);

/// A thing a fighter holds or throws.
pub struct Prop {
    pub body: Body,
    /// Mr. Game & Watch's: the joints of the figure, and of the line around it.
    pub lists: Option<[Vec<usize>; 2]>,
    /// Of how it looks, to know Melee's own by.
    pub print: u32,
}

struct Attribute {
    kind: u32,
    /// 1: in the list itself; 2 and 3: a one or two byte number of an array's.
    by: u32,
    count: u32,
    format: u32,
    fraction: u8,
    stride: usize,
    array: Option<usize>,
}

/// The top of a skeleton, and a joint that one's mesh may be hung on (`JOBJ_SKELETON_ROOT`, `JOBJ_SKELETON`).
const SKELETON_TOP: u32 = 1 << 1;
const SKELETON: u32 = 1 << 0;

/// From where a mixed mesh of `joint`'s keeps its points to where they stood with the whole body, as the game has it. None:
/// they are there already, as all of Melee's own are, whose mixed meshes are the top joint's. Tools hang a crown or a cape
/// from a joint in the body, and then its points are as seen from there.
fn mixed_from(joints: &[Joint], flags: &[u32], joint: usize) -> Result<Option<Mat>> {
    if flags[joint] & SKELETON_TOP != 0 {
        return Ok(None);
    }
    let Some(of) = std::iter::successors(Some(joint), |&j| joints[j].parent).find(|&j| flags[j] & (SKELETON_TOP | SKELETON) != 0) else {
        return Ok(None);
    };
    let bound = || joints[of].unbind.inverse().ok_or_else(damaged);
    if of == joint {
        return bound().map(Some);
    }
    let there = joints[of].world.inverse().ok_or_else(damaged)?.times(&joints[joint].world);
    Ok(Some(if flags[of] & SKELETON_TOP != 0 { there } else { bound()?.times(&there) }))
}

const NORMAL_OR_COLOUR: [usize; 6] = [2, 3, 4, 2, 3, 4];

impl Dat<'_> {
    /// The costume's own model (not its texture animations).
    pub fn body(&self) -> Result<Body> {
        let of = |end: &str| self.roots.iter().find(|(n, _)| n.ends_with(end) && !n.contains("matanim"));
        let root = of("_Share_joint").or_else(|| of("_joint")).ok_or("There is no Melee costume in the file.")?.1;
        // Jigglypuff's file has her hat beside her: joints of its own.
        self.model(root, self.roots.iter().find(|(n, at)| n.contains("Hat") && n.ends_with("_joint") && !n.contains("matanim") && *at != root).map(|r| r.1))
    }

    /// Where the fighter's own file (`PlGw.dat`) has what the fighter is; none in a costume's.
    fn fighter(&self) -> Option<usize> {
        self.roots.iter().find(|(n, _)| n.starts_with("ftData")).map(|r| r.1)
    }

    /// Of the fighter's own file: a thing the fighter holds or throws, by its number there.
    pub fn prop(&self, number: usize) -> Result<Option<Prop>> {
        let Some(items) = self.fighter().map(|f| self.pointer(f + 0x48)).transpose()?.flatten() else { return Ok(None) };
        let Some(item) = self.pointer(items + 4 * number)? else { return Ok(None) };
        let Some(root) = self.pointer(item + 0x10)?.map(|m| self.pointer(m)).transpose()?.flatten() else { return Ok(None) };
        // (Mr. Game & Watch's begin with the joints of the figure and those of the line around it.)
        let lists = match self.pointer(item + 4)?.map(|own| self.pointer(own)).transpose()?.flatten() {
            Some(p) if self.is_flat() => Some([self.list(p)?, self.list(p + 8)?]),
            _ => None,
        };
        let body = self.model(root, None)?;
        Ok(Some(Prop { print: self.print(&body, lists.is_some()), body, lists }))
    }

    /// Of a thing's shape and pictures, and its colours unless the fighter's are put on it.
    fn print(&self, body: &Body, painted: bool) -> u32 {
        let mut print = 0x811C_9DC5_u32;
        let mut add = |v: u32| print = (print ^ v).wrapping_mul(0x0100_0193);
        for p in &body.parts {
            p.points.iter().flat_map(|q| q.place).for_each(|v| add((v * 64.0).round() as i32 as u32));
            p.triangles.iter().flatten().for_each(|&v| add(v));
            if !painted {
                add(u32::from_be_bytes(p.material.diffuse));
            }
            for (pixels, palette) in p.material.layers.iter().filter_map(|l| self.pixels(&l.texture).ok()) {
                pixels.iter().chain(palette.unwrap_or_default()).for_each(|&b| add(u32::from(b)));
            }
        }
        print
    }

    fn list(&self, at: usize) -> Result<Vec<usize>> {
        let count = usize::from(self.u16(at)?);
        Ok(self.pointer(at + 4)?.map(|p| self.bytes(p, count)).transpose()?.unwrap_or_default().iter().map(|&b| usize::from(b)).collect())
    }

    fn is_flat(&self) -> bool {
        self.roots.iter().any(|(n, _)| n == "ftDataGamewatch")
    }

    /// Of Mr. Game & Watch's own file: the colour of each of his costumes, and that of the line around him, whose alpha
    /// is how much of it there is.
    pub fn flat_colours(&self) -> Result<Option<FlatColours>> {
        let Some(own) = self.fighter().filter(|_| self.is_flat()).map(|f| self.pointer(f + 4)).transpose()?.flatten() else { return Ok(None) };
        let b = self.bytes(own + 4, 20)?;
        let colour = |i: usize| [b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]];
        Ok(Some(([0, 1, 2, 3].map(colour), colour(4))))
    }

    fn model(&self, root: usize, mut hat: Option<usize>) -> Result<Body> {
        let mut joints: Vec<Joint> = Vec::new();
        let mut kinds: Vec<u32> = Vec::new();
        let mut objects = Vec::new();
        let mut number_of = HashMap::new();
        // (Children before brothers, as the game numbers them.)
        let mut left = vec![(root, None::<usize>)];
        let mut own_objects = None;
        loop {
            let Some((at, parent)) = left.pop() else {
                own_objects.get_or_insert(objects.len());
                let Some(hat) = hat.take() else { break };
                left.push((hat, None));
                continue;
            };
            if joints.len() >= MAX_JOINTS || number_of.contains_key(&at) {
                return Err(damaged());
            }
            let flags = self.u32(at + 4)?;
            let own = Mat::placed(self.vec3(at + 20)?, self.vec3(at + 32)?, self.vec3(at + 44)?);
            let (parent, world) = match parent {
                Some(p) => (parent, joints[p].world.times(&own)),
                None if joints.is_empty() => (None, own),
                // (The game puts the hat where this joint is, turned as it is, whatever the file says of its place.)
                None => {
                    let on = HAT_ON.min(joints.len() - 1);
                    (Some(on), joints[on].world)
                }
            };
            let unbind = match self.pointer(at + 56)? {
                Some(m) => Mat::rows(std::array::from_fn(|i| self.f32(m + 4 * i).unwrap_or(f32::NAN))),
                None => world.inverse().ok_or_else(damaged)?,
            };
            if !unbind.is_finite() {
                return Err(damaged());
            }
            let number = joints.len();
            number_of.insert(at, number);
            joints.push(Joint { parent, world, unbind });
            kinds.push(flags);
            if let Some(next) = self.pointer(at + 12)? {
                left.push((next, parent));
            }
            const INSTANCE: u32 = 1 << 12;
            const NO_OBJECTS: u32 = 1 << 5 | 1 << 14;
            if let Some(child) = self.pointer(at + 8)?.filter(|_| flags & INSTANCE == 0) {
                left.push((child, Some(number)));
            }
            if flags & NO_OBJECTS == 0 {
                let mut object = self.pointer(at + 16)?;
                while let Some(o) = object {
                    objects.push((number, o));
                    if objects.len() > MAX_PARTS {
                        return Err(damaged());
                    }
                    object = self.pointer(o + 4)?;
                }
            }
        }
        let mut body = Body { joints, parts: Vec::new(), objects: own_objects.unwrap_or(objects.len()), notes: Vec::new() };
        let (mut triangles, mut meshes) = (0, 0);
        for (number, (joint, at)) in objects.into_iter().enumerate() {
            let Some(material) = self.pointer(at + 8)? else { continue };
            let material = self.material(material)?;
            let mut mesh = self.pointer(at + 12)?;
            while let Some(m) = mesh {
                meshes += 1;
                if meshes > MAX_MESHES {
                    return Err(damaged());
                }
                let flags = self.u16(m + 12)?;
                let mut part = Part { number, material: material.clone(), cull: u32::from(flags >> 14), points: Vec::new(), triangles: Vec::new() };
                if flags & 0x3000 == 0x1000 {
                    body.notes.push(format!("object {number} changes its shape and was left out"));
                } else {
                    self.mesh(m, flags, joint, &number_of, &mut part)?;
                    if let Some(from) = if flags & 0x3000 == 0x2000 { mixed_from(&body.joints, &kinds, joint)? } else { None } {
                        for p in &mut part.points {
                            (p.place, p.normal, p.blended) = (from.point(p.place), from.normal(p.normal), true);
                        }
                    }
                    triangles += part.triangles.len();
                    if triangles > MAX_TRIANGLES {
                        return Err("The Melee costume has too many triangles.".into());
                    }
                    if !part.triangles.is_empty() {
                        body.parts.push(part);
                    }
                }
                mesh = self.pointer(m + 4)?;
            }
        }
        Ok(body)
    }

    fn material(&self, at: usize) -> Result<Material> {
        let colours = self.pointer(at + 12)?;
        let mut material = Material {
            mode: self.u32(at + 4)?,
            diffuse: [255; 4],
            alpha: 1.0,
            pixels: self.pointer(at + 20)?.map(|p| self.bytes(p, 12)).transpose()?.and_then(|b| b.try_into().ok()),
            layers: Vec::new(),
        };
        if let Some(c) = colours {
            material.diffuse.copy_from_slice(self.bytes(c + 4, 4)?);
            material.alpha = self.f32(c + 12)?.clamp(0.0, 1.0);
        }
        let mut layer = self.pointer(at + 8)?;
        while let Some(t) = layer {
            if material.layers.len() >= MAX_LAYERS {
                break;
            }
            if let Some(l) = self.layer(t)? {
                material.layers.push(l);
            }
            layer = self.pointer(t + 4)?;
        }
        Ok(material)
    }

    fn layer(&self, t: usize) -> Result<Option<Layer>> {
        let Some(image) = self.pointer(t + 0x4C)? else { return Ok(None) };
        let Some(at) = self.pointer(image)? else { return Ok(None) };
        let mut texture = Texture { format: self.u32(image + 8)?, width: self.u16(image + 4)?, height: self.u16(image + 6)?, at, palette: None };
        if matches!(texture.format, 8..=10) {
            let Some(palette) = self.pointer(t + 0x50)? else { return Ok(None) };
            let Some(colours) = self.pointer(palette)? else { return Ok(None) };
            texture.palette = Some((self.u32(palette + 4)?, colours, self.u16(palette + 12)?));
        }
        let scale = self.vec3(t + 0x1C)?;
        let shift = self.vec3(t + 0x28)?;
        Ok(Some(Layer {
            texture,
            wrap: [self.u32(t + 0x34)?, self.u32(t + 0x38)?],
            repeat: [f32::from(self.u8(t + 0x3C)?.max(1)), f32::from(self.u8(t + 0x3D)?.max(1))],
            scale: [scale[0], scale[1]],
            turn: self.f32(t + 0x18)?,
            shift: [shift[0], shift[1]],
            flags: self.u32(t + 0x40)?,
            blending: self.f32(t + 0x44)?.clamp(0.0, 1.0),
            source: self.u32(t + 0xC)?,
        }))
    }

    /// A texture's pixels; its palette's colours.
    pub fn pixels(&self, t: &Texture) -> Result<(&[u8], Option<&[u8]>)> {
        if t.width == 0 || t.height == 0 || t.width > 1024 || t.height > 1024 {
            return Err(damaged());
        }
        let size = ppo_brawl_assets::formats::gx::gx_image_size(t.format, usize::from(t.width), usize::from(t.height)).map_err(|e| e.to_string())?;
        let pixels = self.bytes(t.at, size)?;
        let palette = t.palette.map(|(_, at, count)| self.bytes(at, 2 * usize::from(count))).transpose()?;
        Ok((pixels, palette))
    }

    fn attributes(&self, mut at: usize) -> Result<Vec<Attribute>> {
        let mut out = Vec::new();
        while self.u32(at)? != 0xFF {
            if out.len() >= 24 {
                return Err(damaged());
            }
            out.push(Attribute {
                kind: self.u32(at)?,
                by: self.u32(at + 4)?,
                count: self.u32(at + 8)?,
                format: self.u32(at + 12)?,
                fraction: self.u8(at + 16)?.min(31),
                stride: usize::from(self.u16(at + 18)?),
                array: self.pointer(at + 20)?,
            });
            at += 24;
        }
        Ok(out)
    }

    fn numbers(&self, a: &Attribute, at: usize, count: usize) -> Result<[f32; 3]> {
        let unit = 1.0 / (1u32 << a.fraction) as f32;
        let mut out = [0.0; 3];
        for (i, v) in out.iter_mut().enumerate().take(count) {
            *v = match a.format {
                0 => f32::from(self.u8(at + i)?) * unit,
                1 => f32::from(self.u8(at + i)? as i8) * unit,
                2 => f32::from(self.u16(at + 2 * i)?) * unit,
                3 => f32::from(self.u16(at + 2 * i)? as i16) * unit,
                4 => self.f32(at + 4 * i)?,
                _ => return Err(damaged()),
            };
        }
        Ok(out)
    }

    fn colour(&self, format: u32, at: usize) -> Result<[u8; 4]> {
        let widen = |v: u32, bits: u32| (v * 255 / ((1 << bits) - 1)) as u8;
        Ok(match format {
            0 => {
                let v = u32::from(self.u16(at)?);
                [widen(v >> 11, 5), widen(v >> 5 & 63, 6), widen(v & 31, 5), 255]
            }
            1 | 2 => [self.u8(at)?, self.u8(at + 1)?, self.u8(at + 2)?, 255],
            3 => {
                let v = u32::from(self.u16(at)?);
                [12, 8, 4, 0].map(|s| widen(v >> s & 15, 4))
            }
            4 => {
                let v = u32::from(self.u8(at)?) << 16 | u32::from(self.u8(at + 1)?) << 8 | u32::from(self.u8(at + 2)?);
                [18, 12, 6, 0].map(|s| widen(v >> s & 63, 6))
            }
            _ => [self.u8(at)?, self.u8(at + 1)?, self.u8(at + 2)?, self.u8(at + 3)?],
        })
    }

    /// The joints each of a mesh's matrices mixes.
    fn envelopes(&self, mut at: usize, number_of: &HashMap<usize, usize>) -> Result<Vec<Vec<(usize, f32)>>> {
        let mut out = Vec::new();
        while let Some(mut list) = self.pointer(at)? {
            if out.len() >= 64 {
                return Err(damaged());
            }
            let mut mix = Vec::new();
            while let Some(joint) = self.pointer(list)? {
                if mix.len() >= MAX_WEIGHTS {
                    return Err(damaged());
                }
                mix.push((*number_of.get(&joint).ok_or_else(damaged)?, self.f32(list + 4)?));
                list += 8;
            }
            out.push(mix);
            at += 4;
        }
        Ok(out)
    }

    fn mesh(&self, at: usize, flags: u16, joint: usize, number_of: &HashMap<usize, usize>, part: &mut Part) -> Result<()> {
        let Some(attributes) = self.pointer(at + 8)? else { return Ok(()) };
        let attributes = self.attributes(attributes)?;
        let Some(list) = self.pointer(at + 16)? else { return Ok(()) };
        let list = self.bytes(list, 32 * usize::from(self.u16(at + 14)?))?;
        let hung = self.pointer(at + 20)?;
        let envelopes = match (flags & 0x3000, hung) {
            (0x2000, Some(h)) => self.envelopes(h, number_of)?,
            // Two joints at most: its own, and the one it names.
            (0, Some(other)) => vec![vec![(joint, 1.0)], vec![(*number_of.get(&other).unwrap_or(&joint), 1.0)]],
            _ => vec![vec![(joint, 1.0)]],
        };
        let mut made: HashMap<&[u8], u32> = HashMap::new();
        let mut p = 0;
        while p < list.len() && list[p] & 0x80 != 0 {
            let kind = list[p] & 0xF8;
            let count = usize::from(u16::from_be_bytes([*list.get(p + 1).ok_or_else(damaged)?, *list.get(p + 2).ok_or_else(damaged)?]));
            p += 3;
            let mut ids = Vec::with_capacity(count);
            for _ in 0..count {
                let from = p;
                for a in &attributes {
                    p += match (a.kind, a.by) {
                        (_, 0) => 0,
                        (0..=8, _) => 1,
                        (_, 1) if matches!(a.kind, 11 | 12) => NORMAL_OR_COLOUR.get(a.format as usize).copied().ok_or_else(damaged)?,
                        (_, 1) => return Err(damaged()),
                        (_, by) => by as usize - 1,
                    };
                }
                let own = list.get(from..p).ok_or_else(damaged)?;
                let id = match made.get(own) {
                    Some(&id) => id,
                    None => {
                        let id = part.points.len() as u32;
                        part.points.push(self.point(&attributes, own, &envelopes)?);
                        made.insert(own, id);
                        id
                    }
                };
                ids.push(id);
            }
            let mut add = |a: u32, b: u32, c: u32| {
                if a != b && b != c && a != c {
                    part.triangles.push([a, b, c]);
                }
            };
            match kind {
                0x80 => ids.chunks_exact(4).for_each(|q| {
                    add(q[0], q[1], q[2]);
                    add(q[0], q[2], q[3]);
                }),
                0x90 => ids.chunks_exact(3).for_each(|t| add(t[0], t[1], t[2])),
                0x98 => ids.windows(3).enumerate().for_each(|(i, t)| if i % 2 == 0 { add(t[0], t[1], t[2]) } else { add(t[1], t[0], t[2]) }),
                0xA0 => (2..ids.len()).for_each(|i| add(ids[0], ids[i - 1], ids[i])),
                _ => {}
            }
        }
        Ok(())
    }

    fn point(&self, attributes: &[Attribute], own: &[u8], envelopes: &[Vec<(usize, f32)>]) -> Result<Point> {
        let mut out = Point { uv: [[0.0; 2]; 2], colour: [255; 4], hangs: Vec::new(), place: [0.0; 3], normal: [0.0, 0.0, 1.0], blended: false };
        let mut matrix = 0;
        let mut p = 0;
        for a in attributes {
            if a.by == 0 {
                continue;
            }
            if a.kind <= 8 {
                if a.kind == 0 {
                    matrix = usize::from(own[p]) / 3;
                }
                p += 1;
                continue;
            }
            if a.by == 1 {
                let size = NORMAL_OR_COLOUR[a.format as usize];
                if a.kind == 11 {
                    let mut raw = [255u8; 4];
                    raw[..size].copy_from_slice(&own[p..p + size]);
                    out.colour = direct_colour(a.format, raw);
                }
                p += size;
                continue;
            }
            let i = if a.by == 2 { usize::from(own[p]) } else { usize::from(u16::from_be_bytes([own[p], own[p + 1]])) };
            p += a.by as usize - 1;
            let Some(array) = a.array else { continue };
            let at = array + i * a.stride;
            match a.kind {
                9 => out.place = self.numbers(a, at, if a.count == 0 { 2 } else { 3 })?,
                10 | 25 => out.normal = self.numbers(a, at, 3)?,
                11 => out.colour = self.colour(a.format, at)?,
                13 | 14 => {
                    let uv = self.numbers(a, at, if a.count == 0 { 1 } else { 2 })?;
                    out.uv[a.kind as usize - 13] = [uv[0], uv[1]];
                }
                _ => {}
            }
        }
        out.hangs = envelopes.get(matrix).or(envelopes.first()).ok_or_else(damaged)?.clone();
        out.blended = out.hangs.len() > 1;
        if out.hangs.is_empty() {
            return Err(damaged());
        }
        Ok(out)
    }
}

fn direct_colour(format: u32, b: [u8; 4]) -> [u8; 4] {
    let widen = |v: u32, bits: u32| (v * 255 / ((1 << bits) - 1)) as u8;
    let two = u32::from(b[0]) << 8 | u32::from(b[1]);
    match format {
        0 => [widen(two >> 11, 5), widen(two >> 5 & 63, 6), widen(two & 31, 5), 255],
        3 => [12, 8, 4, 0].map(|s| widen(two >> s & 15, 4)),
        4 => {
            let three = two << 8 | u32::from(b[2]);
            [18, 12, 6, 0].map(|s| widen(three >> s & 63, 6))
        }
        5 => b,
        _ => [b[0], b[1], b[2], 255],
    }
}
