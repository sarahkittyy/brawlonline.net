//! A model's materials: their textures, and the colour mixing they ask of the console's graphics chip.

use crate::bytes::Bytes;
use crate::simd::{max, min};
use crate::texture::{Pixels, Wrap};
use crate::vec3::Vec3;
use std::rc::Rc;

pub const MAX_LAYERS: usize = 8;
const MAX_STAGES: i32 = 16;
/// A material's `cull` of a part that is never drawn.
pub const NEVER_DRAWN: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    /// Painted on, by the points' own coordinates.
    Uv,
    Camera,
    /// Another reflection; whether the coordinates are the points' all the same.
    Other { uv: bool },
}

#[derive(Clone)]
pub struct Layer<'a> {
    pub texture_name: &'a [u8],
    pub texture: Option<Rc<Pixels>>,
    pub wrap: [Wrap; 2],
    pub projection: Projection,
    /// It mirrors a light, not the surroundings.
    pub of_light: bool,
    pub uv_row: i32,
    pub scale: [f32; 2],
    pub shift: [f32; 2],
    pub turn_cos: f32,
    pub turn_sin: f32,
    /// Where a reflection is looked up.
    pub axis_x: Vec3,
    pub axis_y: Vec3,
}

/// One step of the colour mixing, as its registers have it.
#[derive(Debug, Clone, Copy)]
pub struct Stage {
    pub colour: i32,
    pub alpha: i32,
    pub layer: Option<usize>,
    pub light_channel: usize,
    pub colour_constant: i32,
    pub alpha_constant: i32,
}

/// Whether the colour painted on the points counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dye {
    No,
    Maybe,
    Yes,
}

#[derive(Clone)]
pub struct Material<'a> {
    pub name: &'a [u8],
    pub cull: i32,
    pub alpha_test: i32,
    pub blend: bool,
    pub additive: bool,
    /// How the console mixes it with what is behind, and whether that hides it.
    pub blend_mode: i32,
    pub tests_depth: bool,
    /// The alpha of its light; `None`: that painted on the points.
    pub light_alpha: Option<f32>,
    /// Its colour under light from all around; `None`: that painted on the points.
    pub ambient: Option<[f32; 3]>,
    /// Its lights and its fog, by their number in the stage's scene.
    pub light_set: Option<usize>,
    pub fog: Option<usize>,
    /// See-through materials are drawn in order, and only some block what comes after.
    pub draw_order: i32,
    pub hides_later: bool,
    /// It goes over whatever is there, however near that is: an eye on a flat face.
    pub over_all: bool,
    /// Just one lit texture.
    pub simple: bool,
    /// The stages mix in light.
    pub uses_light: bool,
    /// Lights change it; otherwise it glows.
    pub shaded: bool,
    pub reflects: bool,
    /// The reflection turns white at its edge.
    pub halo: bool,
    pub cutout: bool,
    pub see_through: bool,
    pub floats: bool,
    pub painted: bool,
    pub dyed: Dye,
    /// The light channel is for highlights alone.
    pub highlight_only: [bool; 2],
    pub swizzle: [usize; 16],
    pub registers: [f32; 16],
    pub constants: [f32; 16],
    pub full_light: f32,
    pub base_colour: [f32; 3],
    pub tint: [f32; 3],
    /// Of colours that are not from a texture.
    pub strength: f32,
    /// The share of its brightness that is reflections.
    pub mirror: f32,
    pub layers: Vec<Layer<'a>>,
    pub stages: Vec<Stage>,
}

fn read_layers<'a>(b: Bytes<'a>, at: i64) -> Vec<Layer<'a>> {
    let refs = at + b.offset(at + 0x30);
    (0..i64::from(b.i32(at + 0x2C).clamp(0, MAX_LAYERS as i32)))
        .map(|i| {
            let (from, placing, mapping) = (refs + 0x34 * i, at + 0x1AC + 20 * i, at + 0x24C + 0x34 * i);
            let angle = b.f32(placing + 8).to_radians();
            Layer {
                texture_name: b.text(from + b.offset(from)),
                texture: None,
                wrap: [Wrap::of(b.i32(from + 0x18)), Wrap::of(b.i32(from + 0x1C))],
                projection: match b.u8(mapping + 2) {
                    0 => Projection::Uv,
                    1 => Projection::Camera,
                    n => Projection::Other { uv: n == 2 },
                },
                of_light: b.u8(mapping + 1) < 128,
                uv_row: 5 + i as i32,
                scale: [b.f32(placing), b.f32(placing + 4)],
                shift: [b.f32(placing + 12), b.f32(placing + 16)],
                turn_cos: angle.cos(),
                turn_sin: angle.sin(),
                axis_x: Vec3::default(),
                axis_y: Vec3::default(),
            }
        })
        .collect()
}

/// Which stages take light, and how much of it reaches full brightness, as stages can multiply it.
fn find_full_light(stages: &[Stage], highlight_only: [bool; 2]) -> (bool, f32) {
    const GAINS: [f32; 4] = [1.0, 2.0, 4.0, 0.5];
    let mut uses_light = false;
    let mut light = [0f32; 4];
    for s in stages {
        let mut most = 0f32;
        for k in 0..4 {
            let input = (s.colour >> (4 * k) & 15) as usize;
            if input == 10 && s.light_channel < 2 && !highlight_only[s.light_channel] {
                uses_light = true;
                most = max(most, 1.0);
            } else if input < 8 && input % 2 == 0 {
                most = max(most, light[input / 2]);
            }
        }
        light[(s.colour >> 22 & 3) as usize] = most * GAINS[(s.colour >> 20 & 3) as usize];
    }
    (uses_light, if light[0] > 0.0 { 1.0 / light[0] } else { 1.0 })
}

impl<'a> Material<'a> {
    pub fn read(b: Bytes<'a>, at: i64, version: i32, name: &'a [u8]) -> Material<'a> {
        let channel = at + 0x3EC;
        let source = b.i32(channel + 12);
        let mut m = Material {
            name,
            cull: b.i32(at + 0x18),
            alpha_test: 0x3F0000,
            blend: false,
            additive: false,
            blend_mode: 0,
            tests_depth: true,
            light_alpha: (b.i32(channel + 16) & 1 == 0).then(|| b.u8(channel + 7) as f32 / 255.0),
            ambient: (source >> 6 & 1 == 0).then(|| [0, 1, 2].map(|i| b.u8(channel + 8 + i) as f32 / 255.0)),
            light_set: usize::try_from(b.u8(at + 0x1D) as i8).ok(),
            fog: usize::try_from(b.u8(at + 0x1E) as i8).ok(),
            draw_order: 0,
            hides_later: true,
            over_all: false,
            simple: false,
            uses_light: false,
            shaded: source >> 1 & 1 == 1,
            reflects: false,
            halo: false,
            cutout: false,
            see_through: false,
            floats: false,
            painted: false,
            dyed: if source & 1 == 1 { Dye::Maybe } else { Dye::No },
            highlight_only: [0, 1].map(|i| b.i32(channel + 20 * i + 12) & 0x600 == 0x200),
            swizzle: [0; 16],
            registers: [0.0; 16],
            constants: [0.0; 16],
            full_light: 1.0,
            base_colour: [0.0; 3],
            tint: [0.0; 3],
            strength: 1.0,
            mirror: 0.0,
            layers: read_layers(b, at),
            stages: Vec::new(),
        };
        m.read_display_list(b, at + b.offset(at + if version >= 10 { 0x3C } else { 0x38 }));
        let shader = b.offset(at + 0x28);
        if shader != 0 {
            m.read_stages(b, at + shader);
            (m.uses_light, m.full_light) = find_full_light(&m.stages, m.highlight_only);
        }
        if !m.stages.is_empty() && !m.uses_light {
            m.shaded = false;
        }
        // (Parts without textures are painted for half the light.)
        m.strength = if m.layers.is_empty() { 0.5 } else { 1.0 };
        let dyed = m.dyed != Dye::No;
        for i in 0..3 {
            m.base_colour[i] = if dyed { 128.0 } else { b.u8(channel + 4 + i as i64) as f32 } / 255.0;
            m.tint[i] = if dyed || !m.uses_light { 1.0 } else { min(1.0, m.strength * m.base_colour[i] / m.full_light) };
        }
        m.simple = m.is_simple();
        m.reflects = m.layers.iter().any(|l| l.projection != Projection::Uv);
        m
    }

    fn is_simple(&self) -> bool {
        if self.stages.is_empty() {
            return true;
        }
        let [l] = &self.layers[..] else { return false };
        l.projection == Projection::Uv
            && l.uv_row == 5
            && l.scale == [1.0, 1.0]
            && l.turn_cos == 1.0
            && l.shift == [0.0, 0.0]
            && self.uses_light
            && self.tint.iter().sum::<f32>() > 2.99
    }

    fn read_register(&mut self, id: i32, value: i32) {
        let constant = value >> 23 & 1 == 1;
        let (mut low, mut high) = (value & 0x7FF, value >> 12 & 0x7FF);
        if !constant {
            // (Eleven bits with a sign.)
            low = (low ^ 0x400) - 0x400;
            high = (high ^ 0x400) - 0x400;
        }
        let into = if constant { &mut self.constants } else { &mut self.registers };
        let at = (id - 0xE0) as usize / 2 * 4;
        let (first, second) = if id % 2 == 1 { (2, 1) } else { (0, 3) };
        into[at + first] = low as f32 / 255.0;
        into[at + second] = high as f32 / 255.0;
    }

    fn read_display_list(&mut self, b: Bytes, from: i64) {
        let mut at = from;
        while at < from + 0x180 {
            match b.u8(at) {
                0 => at += 1,
                0x10 => {
                    let count = i64::from(b.u16(at + 1)) + 1;
                    let first = i64::from(b.u16(at + 3)) - 0x1040;
                    for (i, layer) in (0i64..).zip(&mut self.layers) {
                        if (first..first + count).contains(&i) {
                            layer.uv_row = b.i32(at + 5 + 4 * (i - first)) >> 7 & 31;
                        }
                    }
                    at += 5 + 4 * count;
                }
                0x61 => {
                    let (id, value) = (b.u8(at + 1), b.i32(at + 1) & 0xFFFFFF);
                    match id {
                        0xF3 => self.alpha_test = value,
                        0x40 => {
                            self.hides_later = value >> 4 & 1 == 1;
                            self.tests_depth = value & 1 == 1;
                            self.over_all = value & 0xF == 0xF;
                        }
                        0x41 => {
                            self.blend = value & 1 == 1;
                            self.additive = value >> 5 & 7 == 1;
                            self.blend_mode = value;
                        }
                        0xE0..=0xE7 => self.read_register(id, value),
                        _ => {}
                    }
                    at += 5;
                }
                _ => break,
            }
        }
    }

    fn read_stages(&mut self, b: Bytes, at: i64) {
        let mut registers = [0i32; 256];
        let mut mask = 0xFFFFFF;
        let mut p = at + 32;
        let end = p + 0x60 + 0x30 * 8;
        while p < end {
            if b.u8(p) != 0x61 {
                p += 1;
                continue;
            }
            let (id, value) = (b.u8(p + 1) as usize, b.i32(p + 1) & 0xFFFFFF);
            p += 5;
            if id == 0xFE {
                mask = value;
            } else {
                registers[id] = registers[id] & !mask | value & mask;
                mask = 0xFFFFFF;
            }
        }
        self.swizzle = std::array::from_fn(|i| (registers[0xF6 + i / 2] >> (i % 2 * 2) & 3) as usize);
        self.stages = (0..b.u8(at + 12).min(MAX_STAGES) as usize)
            .map(|i| {
                let order = registers[0x28 + i / 2] >> (i % 2 * 12);
                let constant = registers[0xF6 + i / 2] >> (4 + i % 2 * 10);
                Stage {
                    colour: registers[0xC0 + 2 * i],
                    alpha: registers[0xC1 + 2 * i],
                    layer: (order & 64 != 0).then_some((order & 7) as usize),
                    light_channel: (order >> 7 & 7) as usize,
                    colour_constant: constant & 31,
                    alpha_constant: constant >> 5 & 31,
                }
            })
            .collect();
    }
}
