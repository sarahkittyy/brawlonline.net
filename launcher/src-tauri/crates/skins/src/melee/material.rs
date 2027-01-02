//! Melee's materials as Brawl's: the record of an MDL0 (version 9) and its shader, in the form Project+'s own have, so
//! that what the game does to a fighter's colours (hit flashes, charging, the Metal Box) works on them.

use super::dat::{Layer, Material, Part};

pub const MATERIAL_SIZE: usize = 0x414;
pub const REF_SIZE: usize = 0x34;
pub const LIST_SIZE: usize = 0x180;
pub const SHADER_SIZE: usize = 0x200;

const SEE_THROUGH: u32 = 1 << 30;
pub const NO_DEPTH: u32 = 1 << 29;
/// It is drawn over what is there, however near that is.
pub const OVER_ALL: u32 = 1 << 27;
pub const LIT: u32 = 1 << 2;
/// Its colour is the points' (bit 1) or its own (bit 0), or both.
pub const POINT_COLOURS: u32 = 1 << 1;
/// No pixel of it is ever drawn, but how near it is gets written first, as Project+ has it (`HSD_PEDesc`).
pub const DEPTH_ALONE: [u8; 12] = [0x30, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0];
/// More textures than any skin needs; the shader has room for eight steps.
const MOST_LAYERS: usize = 4;

/// What a texture on a material is looked up by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LookUp {
    /// The points' own coordinates: which set of the object's.
    Uv(usize),
    Surface,
}

pub struct Ref {
    pub texture: usize,
    pub wrap: [u32; 2],
    pub by: LookUp,
}

/// One of Brawl's materials, before it has a place in a file.
pub struct Look {
    pub refs: Vec<Ref>,
    /// The layers looked up by the points' coordinates, in the order of the object's sets.
    pub uvs: Vec<Layer>,
    pub shader: Vec<u8>,
    pub see_through: bool,
    pub cull: u32,
    list: Vec<u8>,
    depth_first: bool,
    lit: bool,
    channels: u8,
    stages: u8,
    /// Its steel copy, which the Metal Box shows.
    metal: bool,
}

impl Material {
    /// What is behind it may show.
    pub fn seen_through(&self) -> bool {
        self.mode & SEE_THROUGH != 0 || self.pixels.is_some_and(|p| p[4] == 1)
    }
}

/// The colour its points get: what the light falls on. (Half of full white, as Project+'s own: the shader takes it
/// four times.)
pub fn point_colour(m: &Material, painted: [u8; 4]) -> [u8; 4] {
    let strength = if m.mode & LIT != 0 { 0.5 } else { 0.25 };
    let by_points = m.mode & POINT_COLOURS != 0;
    let mut out = [0; 4];
    for k in 0..3 {
        let base = if by_points && m.mode & 1 == 0 { 255.0 } else { f32::from(m.diffuse[k]) };
        let paint = if by_points { f32::from(painted[k]) / 255.0 } else { 1.0 };
        out[k] = (base * paint * strength).round() as u8;
    }
    let paint = if by_points { f32::from(painted[3]) } else { 255.0 };
    out[3] = (paint * m.alpha).round() as u8;
    out
}

/// Nothing of it is seen: modders hide a part so (Jigglypuff's hat, where the skin has another head).
pub fn is_clear(p: &Part) -> bool {
    const BY_ITS_ALPHA: u8 = 4;
    let m = &p.material;
    let mixed = m.pixels.map_or(m.mode & SEE_THROUGH != 0, |p| p[4] == 1 && p[5] == BY_ITS_ALPHA && matches!(p[6], 1 | 5));
    mixed && p.points.iter().all(|q| point_colour(m, q.colour)[3] == 0)
}

fn bp(out: &mut Vec<u8>, register: u8, value: u32) {
    out.push(0x61);
    out.extend_from_slice(&((u32::from(register) << 24) | (value & 0xFF_FFFF)).to_be_bytes());
}

fn xf(out: &mut Vec<u8>, register: u16, value: u32) {
    out.extend_from_slice(&[0x10, 0, 0]);
    out.extend_from_slice(&register.to_be_bytes());
    out.extend_from_slice(&value.to_be_bytes());
}

fn fill(out: &mut Vec<u8>, to: usize) {
    debug_assert!(out.len() <= to);
    out.resize(to, 0);
}

/// The material's own settings: depth, mixing, colours, and where its textures' coordinates come from.
fn display_list(alpha_test: u32, depth: u32, blend: u32, refs: &[Ref]) -> Vec<u8> {
    let mut l = Vec::with_capacity(LIST_SIZE);
    bp(&mut l, 0xF3, alpha_test);
    bp(&mut l, 0x40, depth);
    bp(&mut l, 0xFE, 0x00_FFE3);
    bp(&mut l, 0x41, blend);
    bp(&mut l, 0x42, 0);
    fill(&mut l, 0x20);
    for base in [0x00_0000, 0x80_0000] {
        // (Registers 1 to 3, each written as often as the chip asks; then the constants.)
        if base == 0 {
            for r in [0xE2u8, 0xE4, 0xE6] {
                bp(&mut l, r, 0);
                (0..3).for_each(|_| bp(&mut l, r + 1, 0));
            }
            fill(&mut l, 0x60);
        } else {
            (0xE0..=0xE7).for_each(|r| bp(&mut l, r, base));
            fill(&mut l, 0xA0);
        }
    }
    bp(&mut l, 0x25, 0);
    bp(&mut l, 0x26, 0);
    fill(&mut l, 0xE0);
    for (i, r) in refs.iter().enumerate() {
        let i = i as u16;
        match r.by {
            LookUp::Uv(set) => {
                xf(&mut l, 0x1040 + i, 0x5200 + 0x80 * (set as u32 + 1));
                xf(&mut l, 0x1050 + i, 3 * u32::from(i));
            }
            LookUp::Surface => {
                xf(&mut l, 0x1040 + i, 0x5086);
                xf(&mut l, 0x1050 + i, 0x100 + 3 * u32::from(i));
            }
        }
    }
    fill(&mut l, LIST_SIZE);
    l
}

/// One step of the chip's colour mixing: `d + (1 - c) * a + c * b`, and the same for alpha.
#[derive(Clone, Copy)]
struct Step {
    texture: Option<usize>,
    light: Option<u32>,
    colour: u32,
    alpha: u32,
    constant: u32,
}

const fn colour(a: u32, b: u32, c: u32, d: u32, scale: u32) -> u32 {
    // (Kept between black and white, into the register the next step reads.)
    a << 12 | b << 8 | c << 4 | d | 1 << 19 | scale << 20
}
const fn alpha(a: u32, b: u32, c: u32, d: u32) -> u32 {
    a << 13 | b << 10 | c << 7 | d << 4 | 1 << 19
}
const ZERO: u32 = 15;
const KEPT: u32 = 0;
const TEXTURE: u32 = 8;
const TEXTURE_ALPHA: u32 = 9;
const LIGHT: u32 = 10;
const LIGHT_ALPHA: u32 = 11;
const ONE: u32 = 12;
const CONSTANT: u32 = 14;
const NO_ALPHA: u32 = 7;
const KEPT_ALPHA: u32 = alpha(KEPT, NO_ALPHA, NO_ALPHA, NO_ALPHA);
const CONSTANT_0: u32 = 12;
const CONSTANT_1: u32 = 13;

/// The last two steps of every material of Project+'s: the game's own flashes, by constants it sets while playing.
const FLASHES: [Step; 2] = [
    Step { texture: None, light: Some(0), colour: colour(ZERO, CONSTANT, LIGHT_ALPHA, KEPT, 0), alpha: KEPT_ALPHA, constant: CONSTANT_1 },
    Step { texture: None, light: None, colour: colour(KEPT, 6, CONSTANT, ZERO, 0), alpha: KEPT_ALPHA, constant: CONSTANT_0 },
];

fn shader(steps: &[Step]) -> Vec<u8> {
    let mut s = vec![0u8; 0x20];
    s[..4].copy_from_slice(&(SHADER_SIZE as u32).to_be_bytes());
    s[12] = steps.len() as u8;
    s[0x10..0x18].fill(0xFF);
    for t in steps.iter().filter_map(|s| s.texture) {
        s[0x10 + t] = t as u8;
    }
    for (i, v) in [0x4, 0xE, 0x0, 0xC, 0x5, 0xD, 0xA, 0xE].into_iter().enumerate() {
        bp(&mut s, 0xFE, 0xF);
        bp(&mut s, 0xF6 + i as u8, v);
    }
    bp(&mut s, 0x27, 0xFF_FFFF);
    fill(&mut s, 0x80);
    for (i, pair) in steps.chunks(2).enumerate() {
        let i = i as u8;
        let from = s.len();
        let of = |k: usize, f: fn(&Step) -> u32, none: u32| pair.get(k).map_or(none, f);
        bp(&mut s, 0xFE, 0xFF_FFF0);
        // (Alpha's constant isn't used.)
        bp(&mut s, 0xF6 + i, (of(0, |s| s.constant, 0) | 28 << 5) << 4 | if pair.len() > 1 { (of(1, |s| s.constant, 0) | 28 << 5) << 14 } else { 0 });
        let order = |s: &Step| s.texture.map_or(0x3F, |t| t as u32 | (t as u32) << 3 | 0x40) | s.light.unwrap_or(7) << 7;
        bp(&mut s, 0x28 + i, of(0, order, 0x3BF) | of(1, order, 0x3BF) << 12);
        for get in [(|s: &Step| s.colour) as fn(&Step) -> u32, |s: &Step| s.alpha] {
            let first = if s.len() - from <= 15 { 0xC0 } else { 0xC1 };
            for k in 0..2u8 {
                match pair.get(usize::from(k)) {
                    Some(step) => bp(&mut s, first + 4 * i + 2 * k, get(step)),
                    None => s.extend_from_slice(&[0; 5]),
                }
            }
        }
        for k in 0..pair.len() as u8 {
            bp(&mut s, 0x10 + 2 * i + k, 0);
        }
        fill(&mut s, from + 0x30);
    }
    fill(&mut s, SHADER_SIZE);
    s
}

/// How a layer is mixed with what is under it: colour and alpha.
fn mixed(l: &Layer, texture: usize, under: u32) -> Step {
    let blend = ((1.0 - l.blending) * 8.0).round().clamp(0.0, 7.0) as u32;
    let colour = match l.colour_by() {
        1 => colour(under, TEXTURE, TEXTURE_ALPHA, ZERO, 0),
        2 => colour(under, TEXTURE, TEXTURE, ZERO, 0),
        3 => colour(under, TEXTURE, CONSTANT, ZERO, 0),
        4 => colour(ZERO, TEXTURE, under, ZERO, 0),
        5 => colour(ZERO, ZERO, ZERO, TEXTURE, 0),
        7 => colour(TEXTURE, ZERO, ZERO, under, 0),
        8 => colour(TEXTURE, ZERO, ZERO, under, 0) | 1 << 18,
        _ => colour(ZERO, ZERO, ZERO, under, 0),
    };
    let base = if under == KEPT { 0 } else { NO_ALPHA };
    let alpha = match (l.alpha_by(), under == KEPT) {
        (3, true) => alpha(NO_ALPHA, 4, 0, NO_ALPHA),
        (3 | 4, false) | (4, _) => alpha(NO_ALPHA, NO_ALPHA, NO_ALPHA, 4),
        (_, true) => alpha(base, NO_ALPHA, NO_ALPHA, NO_ALPHA),
        // (Nothing of the texture's: whole.)
        _ => alpha(NO_ALPHA, NO_ALPHA, NO_ALPHA, 6),
    };
    Step { texture: Some(texture), light: None, colour, alpha, constant: blend }
}

/// `m` as Brawl draws it; `texture` gives each layer's number in the costume, `None` for one left out.
pub fn look(m: &Material, cull: u32, texture: impl Fn(&Layer) -> Option<usize>) -> Look {
    let (mut plain, mut mirrors): (Vec<&Layer>, Vec<&Layer>) = (Vec::new(), Vec::new());
    // (One that is for the shine alone says how glossy the surface is, and Brawl has no such light.)
    // One Melee draws with no light at all, or takes neither colour nor alpha from, isn't drawn there either.)
    const DRAWN: u32 = 0x1D0;
    let does_nothing = |l: &Layer| matches!(l.colour_by(), 0 | 6) && matches!(l.alpha_by(), 0 | 5);
    for l in m.layers.iter().filter(|l| texture(l).is_some() && (l.reflects() || l.flags & DRAWN != 0) && !does_nothing(l)) {
        if l.reflects() { mirrors.push(l) } else { plain.push(l) }
    }
    plain.truncate(MOST_LAYERS - usize::from(!mirrors.is_empty()));
    // (One direction of the surface for a material: the steel copy has the same place for it.)
    mirrors.truncate(1);
    let refs: Vec<Ref> = plain
        .iter()
        .enumerate()
        .map(|(i, l)| (l, LookUp::Uv(i)))
        .chain(mirrors.iter().map(|l| (l, LookUp::Surface)))
        .map(|(l, by)| Ref { texture: texture(l).unwrap_or(0), wrap: l.wrap, by })
        .collect();
    let uvs = plain.iter().map(|l| (*l).clone()).collect();
    let (under, over): (Vec<_>, Vec<_>) = plain.iter().chain(&mirrors).enumerate().partition(|(_, l)| l.is_lit());

    let mut steps = Vec::new();
    for (k, (i, l)) in under.iter().enumerate() {
        steps.push(mixed(l, *i, if k == 0 { ONE } else { KEPT }));
    }
    steps.push(if under.is_empty() {
        Step { texture: None, light: Some(0), colour: colour(ZERO, ZERO, ZERO, LIGHT, 2), alpha: alpha(NO_ALPHA, NO_ALPHA, NO_ALPHA, 5), constant: CONSTANT_0 }
    } else {
        Step { texture: None, light: Some(0), colour: colour(ZERO, KEPT, LIGHT, ZERO, 2), alpha: alpha(NO_ALPHA, 0, 5, NO_ALPHA), constant: CONSTANT_0 }
    });
    for (i, l) in &over {
        steps.push(Step { alpha: KEPT_ALPHA, ..mixed(l, *i, KEPT) });
    }
    steps.extend(FLASHES);

    let see_through = m.seen_through();
    let (mut alpha_test, mut depth, mut blend) = (0x3F_0000, 0x17, 0x34A0);
    if m.mode & NO_DEPTH != 0 {
        depth &= !0x10;
    }
    if see_through {
        // Nothing where the picture is clear, mixed by how clear elsewhere.
        (alpha_test, blend) = (4 << 16 | 7 << 19, 0x34A1);
    }
    if let Some(p) = m.pixels {
        let (kind, from, to, depth_by) = (p[4], u32::from(p[5] & 7), u32::from(p[6] & 7), u32::from(p[8] & 7));
        alpha_test = u32::from(p[1]) | u32::from(p[2]) << 8 | u32::from(p[9] & 7) << 16 | u32::from(p[11] & 7) << 19 | u32::from(p[10] & 3) << 22;
        // (Bits of its flags: colours written, alpha written, ..., depth compared, depth written.)
        depth = u32::from(p[0] >> 4 & 1) | depth_by << 1 | u32::from(p[0] >> 5 & 1) << 4;
        blend = match kind {
            1 => 0x3001 | to << 5 | from << 8,
            3 => 0x3001 | 1 << 11 | to << 5 | from << 8,
            _ => 0x34A0,
        };
    }
    if m.in_order {
        // Behind what is nearer, and no depth of its own yet.
        depth = 0x07;
    }
    let depth_first = matches!(alpha_test >> 16 & 0x3F, 0 | 0x3F);
    Look {
        list: display_list(alpha_test, depth, blend, &refs),
        shader: shader(&steps),
        stages: steps.len() as u8,
        channels: 1,
        refs,
        uvs,
        // (Those that are, the game draws last of all: no longer in order.)
        see_through: see_through && !m.in_order,
        cull,
        depth_first,
        lit: m.mode & LIT != 0,
        metal: false,
    }
}

/// The steel copy of a material: its first texture's place kept, the game's own steel over it.
pub fn steel(of: &Look, steel_texture: usize) -> Look {
    let uvs = of.refs.iter().filter(|r| r.by != LookUp::Surface).count();
    let mut refs: Vec<Ref> = of.refs.iter().take(uvs).map(|r| Ref { texture: r.texture, wrap: r.wrap, by: r.by }).collect();
    refs.push(Ref { texture: steel_texture, wrap: [1, 1], by: LookUp::Surface });
    let steps = [
        Step { texture: Some(uvs), light: Some(0), colour: colour(ZERO, TEXTURE, LIGHT, ZERO, 2), alpha: alpha(NO_ALPHA, 4, 5, NO_ALPHA), constant: CONSTANT_0 },
        Step { texture: None, light: Some(1), colour: colour(LIGHT, ZERO, ZERO, KEPT, 0), alpha: KEPT_ALPHA, constant: CONSTANT_0 },
        Step { texture: None, light: Some(0), colour: colour(ZERO, CONSTANT, LIGHT_ALPHA, KEPT, 0), alpha: KEPT_ALPHA, constant: CONSTANT_1 },
        Step { texture: None, light: None, colour: colour(KEPT, 6, CONSTANT, ZERO, 0), alpha: KEPT_ALPHA, constant: CONSTANT_0 },
    ];
    Look {
        list: display_list(0x3F_0000, 0x17, 0x34A0, &refs),
        shader: shader(&steps),
        stages: 4,
        channels: 2,
        refs,
        uvs: of.uvs.clone(),
        see_through: of.see_through,
        cull: of.cull,
        depth_first: true,
        lit: true,
        metal: true,
    }
}

impl Look {
    /// The material's record but for what depends on its place in the file: sizes, names, its shader, its number.
    pub fn record(&self) -> Vec<u8> {
        let refs = self.refs.len();
        let list_at = (MATERIAL_SIZE + REF_SIZE * refs).next_multiple_of(0x20);
        let mut m = vec![0u8; list_at];
        let mut put = |at: usize, v: u32| m[at..at + 4].copy_from_slice(&v.to_be_bytes());
        put(0x10, if self.see_through { 1 << 31 } else { 0 });
        put(0x18, self.cull);
        put(0x24, u32::MAX);
        put(0x2C, refs as u32);
        put(0x30, if refs > 0 { MATERIAL_SIZE as u32 } else { 0 });
        put(0x38, list_at as u32);
        put(0x1A4, if refs > 7 { u32::MAX } else { (1 << (4 * refs)) - 1 });
        for i in 0..8 {
            put(0x1AC + 20 * i, 1f32.to_bits());
            put(0x1B0 + 20 * i, 1f32.to_bits());
            let by = if self.refs.get(i).is_some_and(|r| r.by == LookUp::Surface) { 1 } else { 0 };
            put(0x24C + 0x34 * i, 0xFFFF_0001 | by << 8);
            for k in [0, 5, 10] {
                put(0x250 + 0x34 * i + 4 * k, 1f32.to_bits());
            }
        }
        // The first light channel: the points' colour under the stage's lights; the steel copy's grey.
        let own = if self.lit { 0x702 } else { 0x500 };
        let light = if self.metal { [0x3F, 0x8080_80FF, u32::MAX, own, own] } else { [0x3F, u32::MAX, u32::MAX, own | 1, own | 1] };
        let second = if self.metal { [0x3F, u32::MAX, 0, 0x202, 0x200] } else { [0xF, 0xFF, 0, 0, 0] };
        for (i, v) in light.into_iter().chain(second).enumerate() {
            put(0x3EC + 4 * i, v);
        }
        for (i, r) in self.refs.iter().enumerate() {
            let at = MATERIAL_SIZE + REF_SIZE * i;
            put(at + 0x10, i as u32);
            put(at + 0x14, i as u32);
            put(at + 0x18, r.wrap[0].min(2));
            put(at + 0x1C, r.wrap[1].min(2));
            put(at + 0x20, 1);
            put(at + 0x24, 1);
        }
        m[0x14..0x18].copy_from_slice(&[refs as u8, self.channels, self.stages, 0]);
        m[0x1C..0x20].copy_from_slice(&[u8::from(self.depth_first), 20, 4, 0]);
        m.extend_from_slice(&self.list);
        m
    }
}
