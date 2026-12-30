//! The console's colour mixing, eight pixels at a time.

use crate::material::{Dye, Material, Projection, Stage, MAX_LAYERS};
use crate::mesh::{Mesh, Triangle, Triangles};
use crate::model::UV_SLOTS;
use crate::simd::{clamp01, max, splat, F8};
use crate::tables::TABLES;
use crate::texture::sample;
use crate::vec3::{Vec3, Vec3x8};

/// Red, green, blue and alpha of eight pixels.
pub type Colour8 = [F8; 4];

#[inline(always)]
fn mix(op: i32, a: F8, b: F8, c: F8, d: F8) -> F8 {
    let (bias, subtract) = (op >> 16 & 3, op >> 18 & 1 == 1);
    let r = if bias == 3 {
        let passes = if subtract { splat(0.002).gt((a - b).abs()) } else { a.gt(b) };
        d + passes.select(c, splat(0.0))
    } else {
        let r = a + (b - a) * c;
        let r = if subtract { d - r } else { d + r } + [0.0, 0.5, -0.5][bias as usize];
        r * [1.0, 2.0, 4.0, 0.5][(op >> 20 & 3) as usize]
    };
    if op >> 19 & 1 == 1 { r.clamp() } else { r.max(splat(-4.0)).min(splat(4.0)) }
}

fn constant(m: &Material, which: i32, channel: usize) -> F8 {
    let which = which as usize;
    splat(match which {
        0..8 => 1.0 - which as f32 / 8.0,
        8..12 => 0.0,
        12..16 => m.constants[(which - 12) * 4 + channel],
        _ => m.constants[(which & 3) * 4 + (which - 16) / 4],
    })
}

fn run_stage(m: &Material, s: &Stage, layers: &[Colour8; MAX_LAYERS], light: &[F8; 3], alpha: F8, registers: &mut [Colour8; 4]) {
    let swizzle = &m.swizzle[(s.alpha >> 2 & 3) as usize * 4..][..4];
    let layer = s.layer.filter(|&l| l < m.layers.len());
    let texture: Colour8 = std::array::from_fn(|i| layer.map_or(splat(1.0), |l| layers[l][swizzle[i]]));
    let has_light = s.light_channel < 2 && !m.highlight_only[s.light_channel];
    let light_alpha = if s.light_channel < 2 { alpha } else { splat(0.0) };

    let colour: [F8; 3] = std::array::from_fn(|i| {
        let [a, b, c, d] = [12, 8, 4, 0].map(|shift| match (s.colour >> shift & 15) as usize {
            8 => texture[i],
            9 => texture[3],
            10 => if has_light { light[i] } else { splat(0.0) },
            11 => light_alpha,
            12 => splat(1.0),
            13 => splat(0.5),
            14 => constant(m, s.colour_constant, i),
            15 => splat(0.0),
            from => registers[from / 2][if from % 2 == 1 { 3 } else { i }],
        });
        mix(s.colour, a, b, c, d)
    });
    let [a, b, c, d] = [13, 10, 7, 4].map(|shift| match (s.alpha >> shift & 7) as usize {
        4 => texture[3],
        5 => light_alpha,
        6 => constant(m, s.alpha_constant, 3),
        7 => splat(0.0),
        from => registers[from][3],
    });
    let alpha = mix(s.alpha, a, b, c, d);
    registers[(s.colour >> 22 & 3) as usize][..3].copy_from_slice(&colour);
    registers[(s.alpha >> 22 & 3) as usize][3] = alpha;
}

pub fn run_stages(m: &Material, layers: &[Colour8; MAX_LAYERS], light: &[F8; 3]) -> Colour8 {
    run_stages_with(m, layers, light, splat(1.0)).map(F8::clamp)
}

/// [`run_stages`] with the light's `alpha`, and nothing cut off.
pub fn run_stages_with(m: &Material, layers: &[Colour8; MAX_LAYERS], light: &[F8; 3], alpha: F8) -> Colour8 {
    let mut registers: [Colour8; 4] = std::array::from_fn(|i| std::array::from_fn(|k| splat(m.registers[i * 4 + k])));
    for s in &m.stages {
        run_stage(m, s, layers, light, alpha, &mut registers);
    }
    registers[0]
}

/// The colour of each texture for the first `count` of eight pixels.
pub fn sample_layers(m: &Material, count: usize, uv: &[[f32; UV_SLOTS]; 8], normal: Vec3x8) -> [Colour8; MAX_LAYERS] {
    let stored = &TABLES.stored;
    let mut out = [[splat(0.0); 4]; MAX_LAYERS];
    for (l, to) in m.layers.iter().zip(&mut out) {
        let (u, v) = if matches!(l.projection, Projection::Uv | Projection::Other { uv: true }) {
            let slot = if l.uv_row >= 5 { ((l.uv_row - 5) * 2 & 15) as usize } else { 0 };
            (F8(uv.map(|p| p[slot])), F8(uv.map(|p| p[slot + 1])))
        } else {
            (normal.dot1(l.axis_x) * 0.5 + 0.5, 0.5 - normal.dot1(l.axis_y) * 0.5)
        };
        let (du, dv) = (u - 0.5, v - 0.5);
        let u = (du * l.turn_cos + dv * l.turn_sin + 0.5 - l.shift[0]) * l.scale[0];
        let v = (dv * l.turn_cos - du * l.turn_sin - 0.5 + l.shift[1]) * l.scale[1] + 1.0;
        for k in 0..count {
            let got = sample(l.texture.as_deref(), l.wrap, u.0[k], v.0[k], stored, stored);
            for (to, got) in to.iter_mut().zip(got) {
                to.0[k] = got;
            }
        }
    }
    out
}

pub fn drop_reflections(m: &Material, layers: &mut [Colour8; MAX_LAYERS]) {
    for (l, colour) in m.layers.iter().zip(layers) {
        if l.projection != Projection::Uv {
            colour[..3].fill(splat(0.0));
        }
    }
}

pub fn full_light(m: &Material) -> [F8; 3] {
    m.tint.map(|t| splat(m.full_light * t))
}

fn passes(how: i32, value: i32, limit: i32) -> bool {
    match how {
        0 => false,
        1 => value < limit,
        2 => value == limit,
        3 => value <= limit,
        4 => value > limit,
        5 => value != limit,
        6 => value >= limit,
        _ => true,
    }
}

/// How much of a pixel a cutout material covers.
pub fn coverage(mesh: &Mesh, m: &Material, t: &Triangle, b: f32, c: f32) -> f32 {
    let uv = mesh.uv_at(t, b, c);
    let alpha = if m.simple {
        let stored = &TABLES.stored;
        m.layers.first().map_or(1.0, |l| sample(l.texture.as_deref(), l.wrap, uv[0], uv[1], stored, stored)[3])
    } else {
        let [na, nb, nc] = t.map(|i| mesh.normals[i as usize]);
        let normal = (na * (1.0 - b - c) + nb * b + nc * c).unit();
        let layers = sample_layers(m, 1, &[uv; 8], Vec3x8::spread(normal));
        run_stages(m, &layers, &full_light(m))[3].0[0]
    };
    if !is_kept(m, alpha) {
        0.0
    } else if m.blend {
        alpha
    } else {
        1.0
    }
}

/// Whether a pixel of this alpha is drawn at all.
pub fn is_kept(m: &Material, alpha: f32) -> bool {
    // (Compared in whole steps, as the console does.)
    let (test, whole) = (m.alpha_test, (alpha * 255.0 + 0.5) as i32);
    let first = passes(test >> 16 & 7, whole, test & 255);
    let second = passes(test >> 19 & 7, whole, test >> 8 & 255);
    match test >> 22 & 3 {
        0 => first && second,
        1 => first || second,
        2 => first != second,
        _ => first == second,
    }
}

/// Some triangles of each material, spread over the model: at most `most` of those `wanted`.
fn some_of(triangles: &Triangles, materials: &[Material], most: usize, wanted: impl Fn(&Material, &Triangle) -> bool, mut f: impl FnMut(usize, &Triangle)) {
    let mut seen = vec![0; materials.len()];
    let step = (triangles.corners.len() / 6000).max(1);
    for (t, id) in triangles.iter().step_by(step) {
        if seen[id] < most && wanted(&materials[id], t) {
            seen[id] += 1;
            f(id, t);
        }
    }
}

/// The share of each material's brightness that comes from reflections.
pub fn measure_reflections(mesh: &mut Mesh, towards_camera: Vec3) {
    let mut totals = vec![(0.0, 0.0); mesh.materials.len()];
    let faces_us = |m: &Material, t: &Triangle| m.reflects && mesh.normals[t[0] as usize].dot(towards_camera) > 0.0;
    some_of(&mesh.all, &mesh.materials, 400, faces_us, |id, t| {
        let (m, point) = (&mesh.materials[id], t[0] as usize);
        let light = [splat(m.full_light); 3];
        let mut layers = sample_layers(m, 1, &[mesh.uvs[point]; 8], Vec3x8::spread(mesh.normals[point]));
        let brightness = |c: Colour8| c[0].0[0] + c[1].0[0] + c[2].0[0];
        let with = brightness(run_stages(m, &layers, &light));
        drop_reflections(m, &mut layers);
        let without = brightness(run_stages(m, &layers, &light));
        totals[id].0 += with;
        totals[id].1 += max(0.0, with - without);
    });
    for (m, (total, reflected)) in mesh.materials.iter_mut().zip(totals) {
        let share = clamp01((reflected / max(total, 1e-4) - 0.12) / 0.25);
        m.mirror = share * share * (3.0 - 2.0 * share);
    }
}

pub fn find_see_through(mesh: &mut Mesh) {
    let mut covered = vec![(0.0, 0.0); mesh.materials.len()];
    some_of(&mesh.all, &mesh.materials, 200, |m, _| m.cutout, |id, t| {
        covered[id].0 += coverage(mesh, &mesh.materials[id], t, 0.33, 0.33);
        covered[id].1 += 1.0;
    });
    for (m, (sum, seen)) in mesh.materials.iter_mut().zip(covered) {
        m.see_through = seen > 0.0 && (m.additive || sum < 0.5 * seen);
    }
}

/// The light a dyed material's points let through.
pub fn dye(m: &Material, uv: &[[f32; UV_SLOTS]; 8], light: &mut [F8; 3]) {
    if m.dyed == Dye::Yes {
        for (j, light) in light.iter_mut().enumerate() {
            *light *= F8(uv.map(|p| (m.strength * p[crate::model::DYE_SLOT + j] / m.full_light).min(1.0)));
        }
    }
}
