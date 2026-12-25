//! The costume's textures (TEX0) and their palettes (PLT0) as pixels, and looking a colour up in them.

use crate::bytes::Bytes;
use std::rc::Rc;

const I4: i32 = 0;
const I8: i32 = 1;
const IA4: i32 = 2;
const IA8: i32 = 3;
const RGB565: i32 = 4;
const RGB5A3: i32 = 5;
const RGBA8: i32 = 6;
const C4: i32 = 8;
const C8: i32 = 9;
const C14: i32 = 10;
const CMPR: i32 = 14;

/// The longest side the console takes, doubled.
const MAX_SIDE: i32 = 2048;

pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub has_alpha: bool,
    pub rgba: Vec<[u8; 4]>,
}

struct Texture<'a> {
    name: &'a [u8],
    file: Bytes<'a>,
    at: i64,
    pixels: Option<Rc<Pixels>>,
}

struct Palette<'a> {
    name: &'a [u8],
    colours: Vec<[u8; 4]>,
}

/// All of a costume's, read when a material asks for one.
#[derive(Default)]
pub struct Textures<'a> {
    textures: Vec<Texture<'a>>,
    palettes: Vec<Palette<'a>>,
}

impl<'a> Textures<'a> {
    pub fn add(&mut self, file: Bytes<'a>, at: i64, name: &'a [u8]) {
        let side = 1..=MAX_SIDE;
        if side.contains(&file.u16(at + 28)) && side.contains(&file.u16(at + 30)) {
            self.textures.push(Texture { name, file, at, pixels: None });
        }
    }

    pub fn add_palette(&mut self, b: Bytes<'a>, at: i64, name: &'a [u8]) {
        let from = at + b.offset(at + 16);
        let format = match b.i32(at + 24) {
            0 => IA8,
            1 => RGB565,
            _ => RGB5A3,
        };
        let colours = (0..i64::from(b.u16(at + 28))).map(|i| decode_colour(b.u16(from + 2 * i), format)).collect();
        self.palettes.push(Palette { name, colours });
    }

    pub fn find(&mut self, name: &[u8]) -> Option<Rc<Pixels>> {
        let texture = self.textures.iter_mut().rfind(|t| t.name == name)?;
        let palette = self.palettes.iter().rfind(|p| p.name == name).map_or(&[][..], |p| &p.colours);
        Some(texture.pixels.get_or_insert_with(|| Rc::new(decode(texture.file, texture.at, palette))).clone())
    }
}

pub fn widen(value: i32, bits: u32) -> u8 {
    (value * 255 / ((1 << bits) - 1)) as u8
}

fn decode_colour(value: i32, format: i32) -> [u8; 4] {
    if format == IA8 {
        let v = value as u8;
        [v, v, v, (value >> 8) as u8]
    } else if format == RGB565 {
        [widen(value >> 11, 5), widen(value >> 5 & 63, 6), widen(value & 31, 5), 255]
    } else if value & 0x8000 != 0 {
        [widen(value >> 10 & 31, 5), widen(value >> 5 & 31, 5), widen(value & 31, 5), 255]
    } else {
        [widen(value >> 8 & 15, 4), widen(value >> 4 & 15, 4), widen(value & 15, 4), widen(value >> 12 & 7, 3)]
    }
}

struct Canvas {
    width: usize,
    height: usize,
    rgba: Vec<[u8; 4]>,
}

impl Canvas {
    fn put(&mut self, x: usize, y: usize, colour: [u8; 4]) {
        if x < self.width && y < self.height {
            self.rgba[y * self.width + x] = colour;
        }
    }
}

/// Four blocks of 4x4, each of two colours and two between them.
fn decode_cmpr(b: Bytes, at: i64, to: &mut Canvas, x: usize, y: usize) {
    for part in 0..4 {
        let at = at + 8 * part as i64;
        let (first, second) = (b.u16(at), b.u16(at + 2));
        let picks = b.i32(at + 4) as u32;
        let blended = first > second;
        let mut c = [[0; 4]; 4];
        c[0] = decode_colour(first, RGB565);
        c[1] = decode_colour(second, RGB565);
        for k in 0..3 {
            let (a, b) = (u32::from(c[0][k]), u32::from(c[1][k]));
            c[2][k] = (if blended { (5 * a + 3 * b) >> 3 } else { (a + b) / 2 }) as u8;
            c[3][k] = if blended { ((3 * a + 5 * b) >> 3) as u8 } else { c[2][k] };
        }
        c[2][3] = 255;
        c[3][3] = if blended { 255 } else { 0 };
        for i in 0..16 {
            to.put(x + part % 2 * 4 + i % 4, y + part / 2 * 4 + i / 4, c[(picks >> (30 - 2 * i) & 3) as usize]);
        }
    }
}

fn decode(b: Bytes, header: i64, palette: &[[u8; 4]]) -> Pixels {
    let (width, height) = (b.u16(header + 28) as usize, b.u16(header + 30) as usize);
    let mut to = Canvas { width, height, rgba: vec![[0; 4]; width * height] };
    let mut at = header + b.offset(header + 16);
    let format = b.i32(header + 32);
    let four_bits = matches!(format, I4 | C4);
    let one_byte = matches!(format, I8 | IA4 | C8);
    let block_width = if four_bits || one_byte || format == CMPR { 8 } else { 4 };
    let block_height = if four_bits || format == CMPR { 8 } else { 4 };

    for y in (0..height).step_by(block_height) {
        for x in (0..width).step_by(block_width) {
            if format == CMPR {
                decode_cmpr(b, at, &mut to, x, y);
                at += 32;
                continue;
            }
            for i in 0..block_width * block_height {
                let n = i as i64;
                let value = if four_bits {
                    b.u8(at + n / 2) >> (if i % 2 == 0 { 4 } else { 0 }) & 15
                } else if one_byte {
                    b.u8(at + n)
                } else {
                    b.u16(at + 2 * n)
                };
                let v = value as u8;
                let colour = match format {
                    I4 => [v * 17; 4],
                    I8 => [v; 4],
                    IA4 => {
                        let c = (v & 15) * 17;
                        [c, c, c, (v >> 4) * 17]
                    }
                    RGBA8 => {
                        let gb = b.u16(at + 32 + 2 * n);
                        [v, (gb >> 8) as u8, gb as u8, (value >> 8) as u8]
                    }
                    C4..=C14 => palette.get((value & 0x3FFF) as usize).copied().unwrap_or_default(),
                    _ => decode_colour(value, format),
                };
                to.put(x + i % block_width, y + i / block_width, colour);
            }
            at += if format == RGBA8 { 64 } else { 32 };
        }
    }
    let has_alpha = to.rgba.iter().any(|p| p[3] < 128);
    Pixels { width, height, has_alpha, rgba: to.rgba }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    Clamp,
    Repeat,
    Mirror,
}

impl Wrap {
    pub fn of(mode: i32) -> Wrap {
        match mode {
            0 => Wrap::Clamp,
            2 => Wrap::Mirror,
            _ => Wrap::Repeat,
        }
    }

    #[inline(always)]
    fn apply(self, v: f32) -> f32 {
        if self == Wrap::Clamp {
            return v.clamp(0.0, 0.99999);
        }
        let whole = v.floor();
        let rest = v - whole;
        if self == Wrap::Mirror && whole as i32 & 1 == 1 { 1.0 - rest } else { rest }
    }

    /// The two pixels around `at`, and how far it is to the second.
    #[inline(always)]
    fn pixels(self, at: f32, size: usize) -> (usize, usize, f32) {
        let x = self.apply(at) * size as f32 + 0.5;
        let left = x as i32 - 1;
        let part = x - 1.0 - left as f32;
        let last = size - 1;
        let around = self == Wrap::Repeat;
        let first = if left < 0 { if around { last } else { 0 } } else { (left as usize).min(last) };
        let second = if left + 1 > last as i32 { if around { 0 } else { last } } else { (left + 1).max(0) as usize };
        (first, second, part)
    }
}

/// The colour at (u, v), between the four pixels around it. `to_colour` turns bytes into the brightness wanted, and
/// `to_alpha` those of the alpha.
#[inline(always)]
pub fn sample(t: Option<&Pixels>, wrap: [Wrap; 2], u: f32, v: f32, to_colour: &[f32; 256], to_alpha: &[f32; 256]) -> [f32; 4] {
    let Some(t) = t else { return [0.5, 0.5, 0.5, 1.0] };
    let (left, right, fx) = wrap[0].pixels(u, t.width);
    let (top, bottom, fy) = wrap[1].pixels(v, t.height);
    let corners = [
        (t.rgba[top * t.width + left], (1.0 - fx) * (1.0 - fy)),
        (t.rgba[top * t.width + right], fx * (1.0 - fy)),
        (t.rgba[bottom * t.width + left], (1.0 - fx) * fy),
        (t.rgba[bottom * t.width + right], fx * fy),
    ];
    let mut out = [0.0; 4];
    for (pixel, weight) in corners {
        for k in 0..3 {
            out[k] += to_colour[usize::from(pixel[k])] * weight;
        }
        out[3] += to_alpha[usize::from(pixel[3])] * weight;
    }
    out
}
