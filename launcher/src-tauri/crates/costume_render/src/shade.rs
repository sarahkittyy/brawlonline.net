//! What colour a pixel of the fighter is: its material under the pose's lights, the sky, and the game's own shading
//! for what mirrors or glows. The numbers were tuned by costume-renderer's authors to look like Project+'s portraits.

use crate::combiner::{drop_reflections, dye, full_light, run_stages, sample_layers, Colour8};
use crate::material::{Dye, Material};
use crate::mesh::{Mesh, Triangle};
use crate::model::{DYE_SLOT, UV_SLOTS};
use crate::pose::Pose;
use crate::shadow::AreaLight;
use crate::simd::{clamp01, max, min, splat, F8};
use crate::tables::{ROUGHNESS, TABLES};
use crate::texture::sample;
use crate::vec3::{vec3, Vec3, Vec3x8};
use std::f32::consts::PI;

const ROUGH4: f32 = ROUGHNESS * ROUGHNESS * ROUGHNESS * ROUGHNESS;
/// Extra shine at grazing angles, how much of it black surfaces keep, and how much comes from the lights.
const EDGE_SHINE: f32 = 1.5;
const EDGE_SHINE_DARK: f32 = 0.5;
const EDGE_SHINE_LIGHTS: f32 = 0.7;
/// How much folds dim the lights in front.
const CREASE_DEPTH: f32 = 0.7;
/// Lifts weak light from behind at the outline, and stops strong light there from turning white.
const RIM_BOOST: f32 = 5.0;
const RIM_LIMIT: f32 = 0.5;
const RIM_WIDTH: f32 = 1.8;
const RIM_ANGLE: f32 = 0.15;
/// Keeps surfaces from shading themselves.
const SHADOW_LIFT: f32 = 0.012;
/// How far mirrors go towards the game's own shading.
const GAME_SHADING: f32 = 0.6;
/// Black never gets darker than this in the game.
const GAME_HAZE: f32 = 11.0 / 255.0;
const SHADOWED_REFLECTION: f32 = 0.5;
/// How much shine picks up the colour of the surface.
const SHINE_TINT: f32 = 0.5;
/// Highlights from the lights in front.
const FRONT_SHINE: f32 = 1.5;
/// How much pale surfaces dim so that highlights show on them.
const PALE_HEADROOM: f32 = 0.3;
/// Where bright colours begin to ease off, and how much colour they keep instead of burning out to white.
const BRIGHT_START: f32 = 0.8;
const BRIGHT_COLOUR: f32 = 0.5;
/// How much is kept of reflections on parts that are not mirrors.
const FAINT_REFLECTION: f32 = 0.4;

/// The camera: where it is, and its directions.
#[derive(Debug, Clone, Copy)]
pub struct View {
    pub right: Vec3,
    pub up: Vec3,
    pub back: Vec3,
    pub eye: Vec3,
}

impl View {
    pub fn of(pose: &Pose) -> View {
        let c = &pose.camera;
        let column = |i: usize| vec3(c[i], c[i + 4], c[i + 8]);
        View { right: column(0), up: column(1), back: column(2), eye: column(3) }
    }
}

/// Where in a triangle a pixel is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hit {
    pub triangle: u32,
    pub b: f32,
    pub c: f32,
}

pub struct Scene<'s> {
    pub pose: &'s Pose,
    pub mesh: &'s Mesh<'s>,
    pub areas: Vec<AreaLight>,
    pub triangles: &'s [Triangle],
    pub view: View,
    pub width: usize,
    pub height: usize,
    /// The light that shows the fighter from the front.
    pub key_light: usize,
    pub focal: f32,
    /// One divided by how far each pixel is; zero: nothing is there.
    pub depth: Vec<f32>,
    pub outline_distance: Vec<f32>,
}

/// What is drawn: colours, and how much of a glow is around each pixel.
pub struct Sheet {
    pub pixels: Vec<[f32; 4]>,
    pub halo: Option<Vec<f32>>,
}

/// Up to eight pixels of one material.
struct Surface {
    count: usize,
    lanes: u32,
    x: [usize; 8],
    y: [usize; 8],
    uv: [[f32; UV_SLOTS]; 8],
    shadow_point: Vec3x8,
    normal: Vec3x8,
    view_normal: Vec3x8,
    to_eye: Vec3x8,
    inverse_depth: F8,
    facing: F8,
}

struct Lighting {
    diffuse: [F8; 3],
    shine: [F8; 3],
    front: F8,
}

fn arccos(x: F8) -> F8 {
    let a = x.abs().min(splat(1.0));
    let r = (1.0 - a).sqrt() * (1.5707288 + a * (-0.2121144 + a * (0.0742610 - a * 0.0187293)));
    splat(0.0).gt(x).select(PI - r, r)
}

fn visible_sky(towards: F8, slope: F8, horizon: F8) -> F8 {
    let rest = 1.0 - horizon * horizon;
    towards * rest + slope * (arccos(horizon) - horizon * rest.max(splat(0.0)).sqrt())
}

/// Linear light as the picture's final brightness.
fn tone_map(surface: [f32; 3], shine: [f32; 3]) -> [f32; 3] {
    let light: [f32; 3] = std::array::from_fn(|j| surface[j] + shine[j]);
    let top = max(light[0], max(light[1], light[2]));
    let gain = if (0.06..1.0).contains(&top) {
        let at = top * 1024.0;
        let i = at as usize;
        let [low, high] = [TABLES.contrast[i], TABLES.contrast[i + 1]];
        low + (high - low) * (at - i as f32)
    } else if top > 0.0 {
        2.0 * top.powf(-0.1)
    } else {
        0.0
    };
    // Only the surface eases off, so highlights stay as bright as they are.
    let peak = max(surface[0], max(surface[1], surface[2])) * gain;
    let room = 1.0 - BRIGHT_START;
    let eased = if peak > BRIGHT_START { (BRIGHT_START + room * (1.0 - ((BRIGHT_START - peak) / room).exp())) / peak } else { 1.0 };
    std::array::from_fn(|j| {
        let burnt = min(1.0, light[j] * gain);
        let kept = min(1.0, (surface[j] * eased + shine[j]) * gain);
        TABLES.srgb(burnt + (kept - burnt) * BRIGHT_COLOUR)
    })
}

/// The lit colour without reflections, and the part that glows by itself.
fn colour_of(m: &Material, s: &Surface) -> ([F8; 3], [F8; 3]) {
    let mut colour = [splat(0.0); 3];
    let mut glow = [splat(0.0); 3];
    if m.simple {
        let layer = m.layers.first();
        for k in 0..8 {
            let uv = &s.uv[k];
            let got = sample(layer.and_then(|l| l.texture.as_deref()), layer.map_or([crate::texture::Wrap::Clamp; 2], |l| l.wrap), uv[0], uv[1], &TABLES.linear, &TABLES.stored);
            for (to, got) in colour.iter_mut().zip(got) {
                to.0[k] = got;
            }
        }
        return (colour, glow);
    }
    let mut light = full_light(m);
    dye(m, &s.uv, &mut light);
    let mut layers = sample_layers(m, s.count, &s.uv, s.normal);
    drop_reflections(m, &mut layers);
    let lit = run_stages(m, &layers, &light);
    let unlit = m.uses_light.then(|| run_stages(m, &layers, &[splat(0.0); 3]));
    for j in 0..3 {
        if let Some(unlit) = &unlit {
            glow[j] = lit[j].min(unlit[j]);
        }
        colour[j] = F8((lit[j] - glow[j]).0.map(|c| TABLES.to_linear(c)));
    }
    (colour, glow)
}

impl Scene<'_> {
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        let inside = x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height;
        inside.then(|| y as usize * self.width + x as usize)
    }

    fn gather(&self, uv_slots: usize, xs: &[usize], y: usize, hits: &[Hit], depth: &[f32]) -> Surface {
        let mesh = self.mesh;
        let nothing = Vec3x8::spread(Vec3::default());
        let mut s = Surface {
            count: xs.len(),
            lanes: (1 << xs.len()) - 1,
            x: [0; 8],
            y: [y; 8],
            uv: [[0.0; UV_SLOTS]; 8],
            shadow_point: nothing,
            normal: nothing,
            view_normal: nothing,
            to_eye: nothing,
            inverse_depth: splat(0.0),
            facing: splat(0.0),
        };
        for k in 0..8 {
            // (With fewer than eight, the first again.)
            let x = xs[if k < xs.len() { k } else { 0 }];
            let index = y * self.width + x;
            let hit = hits[index];
            let t = &self.triangles[hit.triangle as usize];
            let w = [1.0 - hit.b - hit.c, hit.b, hit.c];
            let corners = t.map(|i| mesh.positions[i as usize]);
            let normals = t.map(|i| mesh.normals[i as usize]);
            let blend = |v: [Vec3; 3]| v[0] * w[0] + v[1] * w[1] + v[2] * w[2];
            let at = blend(corners);
            let mut normal = blend(normals).unit();
            let to_eye = self.view.eye - at;
            if normal.dot(to_eye) < 0.0 {
                let mut flat = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
                if flat.dot(to_eye) < 0.0 {
                    flat = flat * -1.0;
                }
                if normal.dot(flat) < 0.0 {
                    normal = normal * -1.0;
                }
            }
            // Shadows are read from a rounded surface, so that flat triangles leave no teeth.
            let mut lift = Vec3::default();
            for j in 0..3 {
                let dip = (at - corners[j]).dot(normals[j]);
                if dip < 0.0 {
                    lift = lift + normals[j] * (-dip * w[j]);
                }
            }
            s.shadow_point.set(k, at + lift);
            s.normal.set(k, normal);
            s.to_eye.set(k, to_eye);
            s.x[k] = x;
            s.inverse_depth.0[k] = depth[index];
            let uv = t.map(|i| &mesh.uvs[i as usize]);
            for j in 0..uv_slots {
                s.uv[k][j] = uv[0][j] * w[0] + uv[1][j] * w[1] + uv[2][j] * w[2];
            }
        }
        s.to_eye = s.to_eye.unit();
        s.facing = s.normal.dot(s.to_eye);
        s.view_normal = Vec3x8 { x: s.normal.dot1(self.view.right), y: s.normal.dot1(self.view.up), z: s.normal.dot1(self.view.back) };
        s
    }

    /// How much sky a point sees past its close neighbours in the picture.
    fn open_sky(&self, s: &Surface) -> F8 {
        let n = s.view_normal;
        let z = 1.0 / s.inverse_depth;
        let radius = 0.4 * self.focal * s.inverse_depth;
        let (from_x, from_y) = (F8(s.x.map(|x| x as f32)), F8(s.y.map(|y| y as f32)));
        let mut seen = splat(0.0);
        for turn in 0..4 {
            let direction: [[f32; 2]; 8] = std::array::from_fn(|k| TABLES.directions[turn * 9 + (s.x[k] * 5 + s.y[k] * 3) % 9]);
            let (cosine, sine) = (F8(direction.map(|d| d[0])), F8(direction.map(|d| d[1])));
            let slope = n.x * cosine + n.y * sine;
            let low = n.z.gt(splat(1e-3)).select(-slope / n.z.max(splat(1e-3)), splat(1e3));
            let start = low / (1.0 + low * low).sqrt();
            let mut top = start;
            for step in 1..=6 {
                let part = step as f32 - 0.5;
                let r = radius * (part * part / 36.0) + 1.0;
                let (x, y) = (from_x + cosine * r, from_y - sine * r);
                let mut found = splat(0.0);
                for k in 0..s.count {
                    if let Some(at) = self.at(x.0[k] as i32, y.0[k] as i32) {
                        found.0[k] = self.depth[at];
                    }
                }
                let rise = z - 1.0 / found.max(splat(1e-6));
                let run = r * z / self.focal;
                let length = (rise * rise + run * run).sqrt();
                let weight = ((1.0 - length * 2.5).max(splat(0.0)) * 2.0).min(splat(1.0));
                let blocks = found.gt(splat(0.0)) & splat(0.8).ge(rise);
                top = blocks.select(top.max(start + (rise / length - start) * weight), top);
            }
            let (full, left) = (visible_sky(n.z, slope, start), visible_sky(n.z, slope, top));
            let least = splat(1e-4);
            seen += (top.gt(start) & full.gt(least)).select((left / full.max(least)).clamp(), splat(1.0));
        }
        seen * 0.25
    }

    /// Thin parts like hair have another edge close by and would turn white all over.
    fn thickness(&self, s: &Surface, k: usize, step: f32) -> f32 {
        let (x, y) = (s.view_normal.x.0[k], s.view_normal.y.0[k]);
        let scale = step / ((x * x + y * y).sqrt() + 1e-6);
        let at = self.at(s.x[k] as i32 - (x * scale) as i32, s.y[k] as i32 + (y * scale) as i32);
        at.map_or(0.0, |at| clamp01((self.outline_distance[at] / step - 0.35) / 0.4))
    }

    fn light_surface(&self, s: &Surface, colour: &[F8; 3], sky: F8) -> Lighting {
        let (n, eye) = (s.normal, s.to_eye);
        let brightest = colour[0].max(colour[1].max(colour[2]));
        let base_shine = 0.08 * brightest;
        let towards = s.facing.max(splat(0.001));
        let flattened = towards.max(splat(0.3));
        let edge_shine = (EDGE_SHINE_DARK + (1.0 - EDGE_SHINE_DARK) * (base_shine * 50.0).min(splat(1.0))) * EDGE_SHINE;
        let graze = F8(towards.0.map(|t| TABLES.grazing[((t * 1024.0) as usize).min(1024)]));
        // Edges shine from the sky, so not where they face the ground.
        let upwards = (0.6 + n.z).clamp();
        let sky_shine = base_shine * (1.04 - 0.572 * ROUGHNESS - 1.04 * graze)
            + edge_shine * upwards * (1.04 * graze + 0.022 * ROUGHNESS - 0.04).max(splat(0.0));

        // A round surface turns side on at its outline, so flat triangles are bent to do the same for light from behind.
        let mut thick = splat(1.0);
        let rim_width = RIM_WIDTH * self.focal / (self.pose.focal * self.pose.width);
        let rim = F8(std::array::from_fn(|k| (-self.outline_distance[s.y[k] * self.width + s.x[k]] / rim_width).exp()));
        for k in 0..8 {
            if rim.0[k] > 0.02 {
                thick.0[k] = self.thickness(s, k, rim_width * 5.0);
            }
        }
        let lean = s.facing.max(splat(RIM_ANGLE)) * (1.0 - rim);
        let stretch = ((1.0 - lean * lean).max(splat(0.0)) / (1.0 - s.facing * s.facing).max(splat(1e-4))).sqrt();
        let along = lean - s.facing * stretch;
        let bent = Vec3x8 { x: n.x * stretch + eye.x * along, y: n.y * stretch + eye.y * along, z: n.z * stretch + eye.z * along };
        let boost = (1.0 + RIM_BOOST * rim * thick * (1.0 - towards) * (1.0 - towards)) * (1.0 - rim * (1.0 - thick));

        let crease = 1.0 - CREASE_DEPTH * (1.0 - sky);
        let spread_out = (flattened * flattened * (1.0 - ROUGH4) + ROUGH4).sqrt();
        let p = s.shadow_point;
        let at = Vec3x8 { x: p.x + n.x * SHADOW_LIFT, y: p.y + n.y * SHADOW_LIFT, z: p.z + n.z * SHADOW_LIFT };
        let tint = colour.map(|c| 1.0 - SHINE_TINT + SHINE_TINT * c / (brightest + 0.002));
        let ambient = self.pose.ambient * sky;
        let mut result = Lighting { diffuse: [ambient; 3], shine: tint.map(|t| ambient * sky_shine * t), front: splat(1.0) };

        for (i, (light, area)) in self.pose.lights.iter().zip(&self.areas).enumerate() {
            let reached = n.dot1(light.to).ge(splat(-(light.angle / 2.0).sin() - 0.02));
            let lanes = reached.bits() & s.lanes;
            if lanes == 0 {
                continue;
            }
            let from_behind = light.casts_shadow && light.to.dot(self.view.back) < 0.0;

            // A few samples settle it, unless the pixel is on a shadow's edge.
            let bias = |angle: F8| 0.008 - 0.006 * angle;
            let (mut least, mut most, mut undecided) = (splat(1.0), splat(if light.casts_shadow { 0.0 } else { 1.0 }), 0);
            if light.casts_shadow {
                for k in area.probes {
                    let angle = n.dot1(area.to[k]);
                    let faces = angle.gt(splat(0.0));
                    let reaches = area.maps[k].look_up(at, bias(angle), faces.bits() & lanes);
                    least = faces.select(least.min(reaches), least);
                    most = faces.select(most.max(reaches), most);
                }
                undecided = (most - least).ge(splat(0.01)).bits() & lanes;
            }

            let (mut diffuse, mut shine, mut unblocked) = (splat(0.0), splat(0.0), splat(0.0));
            for (k, &to) in area.to.iter().enumerate() {
                let mut angle = n.dot1(to).max(splat(0.0));
                let mut reaches = most;
                if undecided != 0 {
                    let exact = area.maps[k].look_up(at, bias(angle), undecided);
                    for lane in (0..8).filter(|lane| undecided >> lane & 1 == 1) {
                        reaches.0[lane] = exact.0[lane];
                    }
                }
                let mut part = angle * reaches;
                let mut seen_from = towards;
                diffuse += part;
                unblocked += angle;
                if light.shine <= 0.0 {
                    continue;
                }
                if from_behind {
                    angle = bent.dot1(to).max(splat(0.0));
                    seen_from = lean.max(splat(0.001));
                    part = angle * reaches;
                }
                let half = Vec3x8 { x: eye.x + to.x, y: eye.y + to.y, z: eye.z + to.z };
                let inverse = 1.0 / (half.dot(half) + 1e-12).sqrt();
                let peak = (angle + seen_from) * inverse;
                let tilt = (eye.dot(half) * inverse).max(splat(0.0));
                let spot = peak * peak * (ROUGH4 - 1.0) + 1.0;
                let hidden = angle * spread_out + flattened * (angle * angle * (1.0 - ROUGH4) + ROUGH4).sqrt();
                let away = (1.0 - tilt).min(splat(0.75));
                let away2 = away * away;
                let away5 = away2 * away2 * away;
                shine += (ROUGH4 / PI * 0.5) / (spot * spot * hidden.max(splat(1e-4)))
                    * (base_shine * (1.0 - away5) + edge_shine * EDGE_SHINE_LIGHTS * away5)
                    * part;
            }
            if from_behind {
                // Light that only squeezes through a gap should stay faint.
                let share = (diffuse / unblocked.max(splat(1e-3))).clamp();
                diffuse *= share * share;
                shine *= share * share;
            } else {
                diffuse *= crease;
                shine *= crease;
            }
            let count = area.to.len() as f32;
            if i == self.key_light {
                result.front = 1.0 - SHADOWED_REFLECTION * ((unblocked - diffuse) / unblocked.max(splat(0.4 * count))).clamp();
            }
            let diffuse = reached.select(diffuse * (1.0 / (PI * count)), splat(0.0));
            let shine = reached.select(shine * (light.shine / count), splat(0.0));

            // Shine from behind rolls off instead of clipping to white, and sooner on dark surfaces.
            let limit = 0.05 + 0.7 * brightest + RIM_LIMIT * rim;
            for j in 0..3 {
                let mut added = light.colour[j] * shine;
                if from_behind {
                    added *= boost;
                    added *= (tint[j] + (1.0 - tint[j]) * rim) / (1.0 + added / limit);
                } else {
                    added = added * FRONT_SHINE;
                }
                result.diffuse[j] += light.colour[j] * diffuse;
                result.shine[j] += added;
            }
        }
        result
    }

    /// The game's own shading, with and without reflections.
    fn shade_like_game(&self, m: &Material, s: &Surface, sky: F8, front: F8) -> (Colour8, Colour8) {
        const LIGHTS: [(Vec3, [f32; 3]); 2] = [
            (Vec3 { x: -0.16, y: -23.3, z: 19.8 }, [76.0, 44.0, 21.0]),
            (Vec3 { x: 9.92, y: 16.23, z: 21.3 }, [166.0, 166.0, 144.0]),
        ];
        const AMBIENT: [f32; 3] = [67.0, 75.0, 110.0];
        let mut light = AMBIENT.map(|a| a / 255.0 * sky);
        for (to, colour) in LIGHTS {
            let angle = s.view_normal.dot1(to.unit()).max(splat(0.0)) * front;
            for j in 0..3 {
                light[j] += angle * (colour[j] / 255.0);
            }
        }
        for j in 0..3 {
            light[j] = if m.shaded {
                light[j].clamp() * m.base_colour[j]
            } else if m.dyed != Dye::No {
                // (Parts that ignore lights are as bright as they are painted.)
                F8(s.uv.map(|p| p[DYE_SLOT + j]))
            } else {
                splat(m.base_colour[j])
            };
        }
        let mut layers = sample_layers(m, s.count, &s.uv, s.normal);
        let with = run_stages(m, &layers, &light);
        drop_reflections(m, &mut layers);
        (with, run_stages(m, &layers, &light))
    }

    /// Draws the pixels `xs` of row `y`, all of material `m`, up to eight of them.
    fn shade(&self, m: &Material, xs: &[usize], y: usize, hits: &[Hit], depth: &[f32], to: &mut Sheet) {
        let row = y * self.width;
        if m.painted {
            let [r, g, b] = m.base_colour.map(|c| TABLES.paint(c));
            xs.iter().for_each(|x| to.pixels[row + x] = [r, g, b, 1.0]);
            return;
        }
        let s = self.gather(if m.simple { 2 } else { UV_SLOTS }, xs, y, hits, depth);
        let (colour, glow) = colour_of(m, &s);
        let sky = self.open_sky(&s);
        let pale = colour[0].min(colour[1].min(colour[2]));
        let light = self.light_surface(&s, &colour, sky);
        let total: [F8; 3] = std::array::from_fn(|j| colour[j] * (1.0 - PALE_HEADROOM * pale) * light.diffuse[j]);
        let like_game = (m.reflects || (!m.shaded && !m.simple)).then(|| self.shade_like_game(m, &s, sky, light.front));

        for (k, x) in xs.iter().enumerate() {
            let surface = total.map(|c| c.0[k]);
            let shine = light.shine.map(|c| c.0[k]);
            let mut out = tone_map(surface, shine);
            for (j, out) in out.iter_mut().enumerate() {
                *out = min(
                    1.0,
                    match &like_game {
                        _ if m.shaded => *out + glow[j].0[k],
                        Some((_, without)) if !m.simple => without[j].0[k],
                        _ => TABLES.srgb(min(1.0, colour[j].0[k])) * min(1.0, m.base_colour[j] / m.full_light),
                    },
                );
            }
            if let (true, Some((with, without))) = (m.reflects, &like_game) {
                // The scene has a rim light already, so faint shine should not stack on it.
                let (surface, shine): (f32, f32) = (surface.iter().sum(), shine.iter().sum());
                let rim = shine / max(1e-4, surface + shine);
                let room = 1.0 - (1.0 - m.mirror) * min(1.0, rim * 1.5);
                let shown = if m.halo { 1.0 } else { FAINT_REFLECTION + (1.0 - FAINT_REFLECTION) * m.mirror };
                let (mut added, mut full) = (0.0, 0.0);
                for (j, out) in out.iter_mut().enumerate() {
                    let without = without[j].0[k];
                    let extra = (with[j].0[k] - without) * shown;
                    let mut v = *out + (without - *out) * GAME_SHADING * m.mirror;
                    v = clamp01(v + extra * room * (1.0 - v * (1.0 - m.mirror)));
                    v += GAME_HAZE * m.mirror * (1.0 - v);
                    *out = v;
                    added += extra;
                    full += v;
                }
                if let (true, Some(halo)) = (m.halo, &mut to.halo) {
                    halo[row + x] = if full > 0.0 { clamp01(added / full * 3.0) } else { 0.0 };
                }
            }
            to.pixels[row + x] = [out[0], out[1], out[2], 1.0];
        }
    }

    /// Draws every pixel `depth` has something at, in runs that share a material.
    pub fn shade_all(&self, materials: &[usize], hits: &[Hit], depth: &[f32], to: &mut Sheet) {
        for y in 0..self.height {
            let mut run = [0; 8];
            let (mut count, mut current) = (0, 0);
            for x in 0..self.width {
                let at = y * self.width + x;
                if depth[at] <= 0.0 {
                    continue;
                }
                let material = materials[hits[at].triangle as usize];
                if count == 8 || (count > 0 && material != current) {
                    self.shade(&self.mesh.materials[current], &run[..count], y, hits, depth, to);
                    count = 0;
                }
                current = material;
                run[count] = x;
                count += 1;
            }
            if count > 0 {
                self.shade(&self.mesh.materials[current], &run[..count], y, hits, depth, to);
            }
        }
    }
}
