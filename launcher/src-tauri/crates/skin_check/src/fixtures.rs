//! Costume files built from scratch for tests (here, in accounts' end-to-end tests and in the
//! launcher's): an ARC with one BRRES holding a model (bones only) and a CMPR texture, and LZ77
//! with literals only. Not real fighters; they pass `check_costume`.

use crate::{BONE_SIZE, MDL0_INFO, MDL0_SECTIONS};

pub fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn push32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn align(b: &mut Vec<u8>, to: usize) {
    while b.len() % to != 0 {
        b.push(0);
    }
}

/// A BRRES being built: names are written at the end and patched in.
pub(crate) struct B {
    b: Vec<u8>,
    /// (where the i32 goes, what it is relative to, the name)
    names: Vec<(usize, usize, String)>,
}

impl B {
    fn name(&mut self, at: usize, base: usize, s: &str) {
        self.names.push((at, base, s.to_string()));
    }

    /// A resource group of `names` at the end; their data offsets are patched by the caller
    /// (returns the group's offset and each entry's data-offset field).
    fn group(&mut self, names: &[&str]) -> (usize, Vec<usize>) {
        let g = self.b.len();
        push32(&mut self.b, (8 + (names.len() + 1) * 16) as u32);
        push32(&mut self.b, names.len() as u32);
        self.b.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // root entry
        let mut fields = Vec::new();
        for n in names {
            let e = self.b.len();
            self.b.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
            push32(&mut self.b, 0);
            push32(&mut self.b, 0);
            self.name(e + 8, g, n);
            fields.push(e + 12);
        }
        (g, fields)
    }

    fn point(&mut self, field: usize, group: usize, target: usize) {
        put32(&mut self.b, field, (target as i64 - group as i64) as i32 as u32);
    }

    fn finish(mut self) -> Vec<u8> {
        align(&mut self.b, 4);
        for (at, base, s) in std::mem::take(&mut self.names) {
            push32(&mut self.b, s.len() as u32);
            let pos = self.b.len();
            self.b.extend_from_slice(s.as_bytes());
            self.b.push(0);
            align(&mut self.b, 4);
            put32(&mut self.b, at, (pos as i64 - base as i64) as i32 as u32);
        }
        let len = self.b.len() as u32;
        put32(&mut self.b, 8, len);
        self.b
    }
}

#[derive(Clone)]
pub struct Bone {
    pub name: &'static str,
    pub parent: i32,
    pub x: f32,
}

pub fn bones(n: usize) -> Vec<Bone> {
    const NAMES: [&str; 6] = ["TopN", "TransN", "HipN", "WaistN", "HeadN", "ShieldN"];
    (0..n).map(|i| Bone { name: NAMES[i % NAMES.len()], parent: i as i32 - 1, x: i as f32 }).collect()
}

/// Writes a version 9 model with `bones` (and nothing else) at the end of `b`.
fn mdl0(b: &mut B, bones: &[Bone], version: u32) -> usize {
    let m = b.b.len();
    b.b.extend_from_slice(b"MDL0");
    push32(&mut b.b, 0); // size
    push32(&mut b.b, version);
    push32(&mut b.b, (-(m as i64)) as u32);
    let sections = b.b.len();
    b.b.extend_from_slice(&[0; MDL0_SECTIONS * 4]);
    let name_field = b.b.len();
    push32(&mut b.b, 0);
    b.name(name_field, m, "Model");
    assert_eq!(b.b.len(), m + MDL0_INFO);
    b.b.extend_from_slice(&[0; 0x40]); // model info
    let names: Vec<&str> = bones.iter().map(|x| x.name).collect();
    let (g, fields) = b.group(&names);
    put32(&mut b.b, sections + 4, (g - m) as u32);
    let mut at = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let o = b.b.len();
        at.push(o);
        let mut d = vec![0u8; BONE_SIZE];
        put32(&mut d, 0, BONE_SIZE as u32);
        put32(&mut d, 4, (m as i64 - o as i64) as i32 as u32);
        put32(&mut d, 0x0C, i as u32);
        put32(&mut d, 0x10, i as u32);
        put32(&mut d, 0x14, 0x31F); // transform flags + visible/geometry bits
        for k in 0..3 {
            put32(&mut d, 0x20 + k * 4, 1.0f32.to_bits());
        }
        put32(&mut d, 0x38, bone.x.to_bits());
        // Where its points go by, and back (of no costume's: all at the origin).
        for place in [0x70, 0xA0] {
            [0, 5, 10].into_iter().for_each(|k| put32(&mut d, place + 4 * k, 1.0f32.to_bits()));
        }
        put32(&mut d, 0x50, (o as f32 + 7.0).to_bits()); // bounding box: follows the mesh, ignored
        b.b.extend_from_slice(&d);
        b.name(o + 8, o, bone.name);
        b.point(fields[i], g, o);
    }
    for (i, bone) in bones.iter().enumerate() {
        if bone.parent >= 0 {
            let p = at[bone.parent as usize];
            put32(&mut b.b, at[i] + 0x5C, (p as i64 - at[i] as i64) as i32 as u32);
        }
    }
    // The order the bones are placed in.
    let (g, fields) = b.group(&["NodeTree"]);
    put32(&mut b.b, sections, (g - m) as u32);
    let tree = b.b.len();
    for (i, bone) in bones.iter().enumerate() {
        b.b.push(2);
        b.b.extend_from_slice(&(i as u16).to_be_bytes());
        b.b.extend_from_slice(&(bone.parent.max(0) as u16).to_be_bytes());
    }
    b.b.push(1);
    align(&mut b.b, 4);
    b.point(fields[0], g, tree);
    let size = (b.b.len() - m) as u32;
    put32(&mut b.b, m + 4, size);
    m
}

/// A CMPR texture of 8x8 (32 bytes of pixels) filled with `fill`.
fn tex0(b: &mut B, fill: u8) -> usize {
    let t = b.b.len();
    let mut d = vec![0u8; 0x40 + 32];
    d[..4].copy_from_slice(b"TEX0");
    let len = d.len() as u32;
    put32(&mut d, 4, len);
    put32(&mut d, 8, 1);
    put32(&mut d, 0x0C, (-(t as i64)) as u32);
    put32(&mut d, 0x10, 0x40);
    d[0x1C..0x1E].copy_from_slice(&8u16.to_be_bytes());
    d[0x1E..0x20].copy_from_slice(&8u16.to_be_bytes());
    put32(&mut d, 0x20, 0xE);
    put32(&mut d, 0x24, 1);
    d[0x40..].fill(fill);
    b.b.extend_from_slice(&d);
    b.name(t + 0x14, t, "Tex");
    t
}

pub fn brres(bones: &[Bone], version: u32, fill: u8) -> Vec<u8> {
    let mut b = B { b: Vec::new(), names: Vec::new() };
    b.b.extend_from_slice(b"bres");
    b.b.extend_from_slice(&[0xFE, 0xFF, 0, 0]);
    push32(&mut b.b, 0);
    b.b.extend_from_slice(&[0, 0x10, 0, 1]);
    b.b.extend_from_slice(b"root");
    push32(&mut b.b, 0);
    let (root_g, root_fields) = b.group(&["3DModels(NW4R)", "Textures(NW4R)"]);
    let (models_g, model_fields) = b.group(&["Model"]);
    let (tex_g, tex_fields) = b.group(&["Tex"]);
    b.point(root_fields[0], root_g, models_g);
    b.point(root_fields[1], root_g, tex_g);
    let root_len = (b.b.len() - 0x10) as u32;
    put32(&mut b.b, 0x14, root_len);
    let m = mdl0(&mut b, bones, version);
    b.point(model_fields[0], models_g, m);
    align(&mut b.b, 4);
    let t = tex0(&mut b, fill);
    b.point(tex_fields[0], tex_g, t);
    b.finish()
}

/// An ARC of `entries` (kind, data).
pub fn arc(entries: &[(i16, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0u8; 0x40];
    out[..4].copy_from_slice(b"ARC\0");
    out[4..6].copy_from_slice(&0x0101u16.to_be_bytes());
    out[6..8].copy_from_slice(&(entries.len() as u16).to_be_bytes());
    for (i, (kind, data)) in entries.iter().enumerate() {
        let mut h = vec![0u8; 0x20];
        h[..2].copy_from_slice(&kind.to_be_bytes());
        h[2..4].copy_from_slice(&(i as u16).to_be_bytes());
        put32(&mut h, 4, data.len() as u32);
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        align(&mut out, 0x20);
    }
    out
}

pub fn costume(bones: &[Bone], fill: u8) -> Vec<u8> {
    arc(&[(2, brres(bones, 9, fill)), (4, Vec::new())])
}

/// LZ77 type 0x11 with literals only (any decoder takes it).
pub fn lz11_literals(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x11, data.len() as u8, (data.len() >> 8) as u8, (data.len() >> 16) as u8];
    for chunk in data.chunks(8) {
        out.push(0);
        out.extend_from_slice(chunk);
    }
    out
}
