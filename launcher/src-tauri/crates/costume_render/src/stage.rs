//! A stage drawn from its models as the game's camera sees it, for its picture on the stage select. Not the fighters'
//! drawing: these are lit by what is painted on them more than by lights, go on to the horizon, and are see-through in
//! many layers, so each part is drawn over the last as the console does it.

use crate::combiner::{is_kept, run_stages_with, sample_layers, Colour8};
use crate::costume::Costume;
use crate::material::{Dye, Material, Projection, NEVER_DRAWN};
use crate::model::{Model, Node, Part, DYE_SLOT, UV_SLOTS};
use crate::scene::{Fog, Lights, Scene};
use crate::simd::{clamp01, max, min, splat, F8};
use crate::vec3::{transform, turn, vec3, Vec3, Vec3x8};
use crate::Rgba;

/// The camera looks down a little, and sees this much of the way up and down (radians).
const PITCH: f32 = 0.12;
const FIELD: f32 = 0.52;
/// Where a stage's backdrop ends inside the picture, it is seen from further away through these: the backdrop grows, the
/// ground stays as large.
const NARROWER: [f32; 3] = [0.34, 0.2, 0.1];
/// How much of a picture may be empty before that.
const EMPTY: f32 = 0.03;
/// What is further before the fighters than this is not drawn, as the game's camera is mostly past it.
const BEFORE: f32 = 120.0;
/// A picture of a dark stage is made this bright where it is brightest, but no more than so many times.
const BRIGHT: f32 = 0.62;
const MOST_GAIN: f32 = 3.0;
/// Pixels drawn to one of the picture, each way.
const FINER: usize = 2;

/// What of the stage is to be seen: where fighters stand, in the game's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub top: f32,
}

/// Where a point is to the camera, and what it carries.
#[derive(Clone, Copy)]
struct Corner {
    /// Right, up and away from the camera.
    at: Vec3,
    /// Where it is on the stage.
    place: Vec3,
    normal: Vec3,
    uv: [f32; UV_SLOTS],
    alpha: f32,
}

impl Corner {
    fn between(&self, b: &Corner, t: f32) -> Corner {
        Corner {
            at: self.at + (b.at - self.at) * t,
            place: self.place + (b.place - self.place) * t,
            normal: self.normal + (b.normal - self.normal) * t,
            uv: std::array::from_fn(|i| self.uv[i] + (b.uv[i] - self.uv[i]) * t),
            alpha: self.alpha + (b.alpha - self.alpha) * t,
        }
    }
}

struct Camera {
    eye: Vec3,
    /// Nothing nearer than this is drawn.
    near: f32,
    /// How much further back it is than with the usual field.
    back: f32,
    up: Vec3,
    away: Vec3,
}

impl Camera {
    /// Sees all of `ground`, a picture `shape` times as wide as it is high.
    fn on(ground: Ground, shape: f32, field: f32) -> Camera {
        let (sin, cos) = PITCH.sin_cos();
        let (up, away) = (vec3(0.0, cos, -sin), vec3(0.0, -sin, -cos));
        let (width, height) = (max(ground.right - ground.left, 40.0), max(ground.top - ground.bottom, 10.0));
        // (Room above for a fighter, and below for what the ground stands on.)
        let half = max(width * 0.62 / shape, max(height * 0.62, width * 0.21));
        let middle = vec3((ground.left + ground.right) / 2.0, (ground.bottom + ground.top) / 2.0 + half * 0.05, 0.0);
        let far = half / (field / 2.0).tan();
        Camera { eye: middle - away * far, near: max(far - BEFORE, 2.0), back: far - half / (FIELD / 2.0).tan(), up, away }
    }

    fn sees(&self, p: Vec3) -> Vec3 {
        let d = p - self.eye;
        vec3(d.x, d.dot(self.up), d.dot(self.away))
    }
}

struct Canvas {
    width: usize,
    height: usize,
    focal: f32,
    near: f32,
    back: f32,
    pixels: Vec<[f32; 4]>,
    /// One divided by how far it is.
    depth: Vec<f32>,
    /// Whether anything was drawn there.
    drawn: Vec<bool>,
}

/// A part of a model as it is drawn.
struct Piece<'m, 'a> {
    material: &'m Material<'a>,
    lights: Option<&'m Lights>,
    fog: Option<&'m Fog>,
    part: &'m Part,
    corners: Vec<Corner>,
    late: bool,
    /// How far its middle is.
    away: f32,
}

fn factor(which: i32, source: f32, source_alpha: f32, there: f32, there_alpha: f32, of_source: bool) -> f32 {
    match which {
        0 => 0.0,
        1 => 1.0,
        2 => if of_source { there } else { source },
        3 => 1.0 - if of_source { there } else { source },
        4 => source_alpha,
        5 => 1.0 - source_alpha,
        6 => there_alpha,
        _ => 1.0 - there_alpha,
    }
}

/// `c` seen through fog, `away` from the camera.
fn fogged(f: &Fog, c: [f32; 4], away: f32) -> [f32; 4] {
    let much = clamp01((away - f.start) / max(f.end - f.start, 1.0));
    [0, 1, 2, 3].map(|k| if k < 3 { c[k] + (f.colour[k] - c[k]) * much } else { c[3] })
}

impl Canvas {
    fn new(camera: &Camera, (width, height): (usize, usize), field: f32) -> Canvas {
        let (count, focal) = (width * height, height as f32 / 2.0 / (field / 2.0).tan());
        Canvas { width, height, focal, near: camera.near, back: camera.back, pixels: vec![[0.0, 0.0, 0.0, 1.0]; count], depth: vec![0.0; count], drawn: vec![false; count] }
    }

    /// How much of it nothing was drawn on.
    fn empty(&self) -> f32 {
        self.drawn.iter().filter(|d| !**d).count() as f32 / self.drawn.len() as f32
    }

    /// Mixes one pixel in as the material says.
    fn put(&mut self, at: usize, m: &Material, c: [f32; 4], depth: f32) {
        self.drawn[at] = true;
        let to = &mut self.pixels[at];
        let (mode, there) = (m.blend_mode, *to);
        for k in 0..3 {
            to[k] = if mode >> 11 & 1 == 1 {
                clamp01(there[k] - c[k])
            } else if m.blend {
                let of_source = factor(mode >> 8 & 7, c[k], c[3], there[k], there[3], true);
                let of_there = factor(mode >> 5 & 7, c[k], c[3], there[k], there[3], false);
                clamp01(c[k] * of_source + there[k] * of_there)
            } else {
                c[k]
            };
        }
        if m.hides_later && m.tests_depth {
            self.depth[at] = depth;
        }
    }

    fn triangle(&mut self, p: &Piece, t: [&Corner; 3]) {
        let m = p.material;
        let (middle_x, middle_y) = (self.width as f32 / 2.0, self.height as f32 / 2.0);
        let inverse = t.map(|c| 1.0 / c.at.z);
        let x = [0, 1, 2].map(|i| middle_x + t[i].at.x * self.focal * inverse[i]);
        let y = [0, 1, 2].map(|i| middle_y - t[i].at.y * self.focal * inverse[i]);
        let (x1, y1, x2, y2) = (x[1] - x[0], y[1] - y[0], x[2] - x[0], y[2] - y[0]);
        let area = x1 * y2 - x2 * y1;
        // (Seen from the front they go round with the clock.)
        if !area.is_finite() || area.abs() < 1e-6 || (m.cull == 1 && area > 0.0) || (m.cull == 2 && area < 0.0) {
            return;
        }
        let range = |v: [f32; 3], size: usize| {
            let (low, high) = (min(v[0], min(v[1], v[2])), max(v[0], max(v[1], v[2])));
            (max(low - 0.5, 0.0).ceil() as usize, (min(high - 0.5, size as f32 - 1.0)).floor())
        };
        let ((left, right), (top, bottom)) = (range(x, self.width), range(y, self.height));
        if right < left as f32 || bottom < top as f32 {
            return;
        }
        let mut run = Run { count: 0, at: [0; 8], depth: [0.0; 8], weights: [[0.0; 3]; 8] };
        for py in top..=bottom as usize {
            for px in left..=right as usize {
                let (dx, dy) = (px as f32 + 0.5 - x[0], py as f32 + 0.5 - y[0]);
                let (b, c) = ((dx * y2 - x2 * dy) / area, (x1 * dy - dx * y1) / area);
                if b < 0.0 || c < 0.0 || b + c > 1.0 {
                    continue;
                }
                let weights = [(1.0 - b - c) * inverse[0], b * inverse[1], c * inverse[2]];
                let depth = weights[0] + weights[1] + weights[2];
                let at = py * self.width + px;
                if m.tests_depth && depth < self.depth[at] {
                    continue;
                }
                run.at[run.count] = at;
                run.depth[run.count] = depth;
                run.weights[run.count] = weights.map(|w| w / depth);
                run.count += 1;
                if run.count == 8 {
                    self.shade(p, t, &run);
                    run.count = 0;
                }
            }
        }
        if run.count > 0 {
            self.shade(p, t, &run);
        }
    }

    fn shade(&mut self, p: &Piece, t: [&Corner; 3], run: &Run) {
        let (m, has_colours) = (p.material, p.part.has_colours);
        let mix = |of: &dyn Fn(&Corner) -> f32| F8(run.weights.map(|w| of(t[0]) * w[0] + of(t[1]) * w[1] + of(t[2]) * w[2]));
        let uv: [[f32; UV_SLOTS]; 8] = run.weights.map(|w| std::array::from_fn(|i| t[0].uv[i] * w[0] + t[1].uv[i] * w[1] + t[2].uv[i] * w[2]));
        let normal = Vec3x8 { x: mix(&|c| c.normal.x), y: mix(&|c| c.normal.y), z: mix(&|c| c.normal.z) }.unit();
        let layers = sample_layers(m, run.count, &uv, normal);
        let own: [F8; 3] = std::array::from_fn(|j| match m.dyed {
            Dye::No => splat(m.base_colour[j]),
            _ if has_colours => F8(uv.map(|p| p[DYE_SLOT + j])),
            _ => splat(1.0),
        });
        let mut light = own;
        if let Some(lights) = p.lights.filter(|_| m.shaded) {
            let around: [F8; 3] = std::array::from_fn(|j| m.ambient.map_or(own[j], |a| splat(a[j])) * lights.ambient.map_or(1.0, |a| a[j]));
            let facing = lights.all.iter().map(|l| {
                let from = |axis: fn(Vec3) -> f32| mix(&|c| axis(l.from) - axis(c.place));
                let to_it = if l.is_far { Vec3x8::spread(l.from) } else { Vec3x8 { x: from(|v| v.x), y: from(|v| v.y), z: from(|v| v.z) }.unit() };
                (l.colour, normal.dot(to_it).max(splat(0.0)))
            });
            let sum = facing.fold(around, |sum, (colour, facing)| std::array::from_fn(|j| sum[j] + facing * colour[j]));
            light = std::array::from_fn(|j| own[j] * sum[j].clamp());
        }
        let alpha = m.light_alpha.map_or_else(|| if has_colours { mix(&|c| c.alpha) } else { splat(1.0) }, splat);
        let out: Colour8 = if m.stages.is_empty() { [light[0], light[1], light[2], alpha] } else { run_stages_with(m, &layers, &light, alpha) };
        let out = out.map(F8::clamp);
        for k in 0..run.count {
            let c = [0, 1, 2, 3].map(|j| out[j].0[k]);
            if is_kept(m, c[3]) {
                let c = p.fog.map_or(c, |f| fogged(f, c, 1.0 / run.depth[k] - self.back));
                self.put(run.at[k], m, c, run.depth[k]);
            }
        }
    }

    fn piece(&mut self, p: &Piece) {
        for t in &p.part.triangles {
            let t = t.map(|i| &p.corners[i as usize]);
            let near = t.map(|c| c.at.z < self.near);
            match near.iter().filter(|n| **n).count() {
                0 => self.triangle(p, t),
                3 => {}
                // Cut where it passes the camera.
                _ => {
                    let mut cut: Vec<Corner> = Vec::with_capacity(4);
                    for i in 0..3 {
                        let (a, b) = (t[i], t[(i + 1) % 3]);
                        if !near[i] {
                            cut.push(*a);
                        }
                        if near[i] != near[(i + 1) % 3] {
                            cut.push(a.between(b, (self.near - a.at.z) / (b.at.z - a.at.z)));
                        }
                    }
                    for i in 2..cut.len() {
                        self.triangle(p, [&cut[0], &cut[i - 1], &cut[i]]);
                    }
                }
            }
        }
    }

    /// How many times brighter the picture is to be.
    fn gain(&self) -> f32 {
        let mut light: Vec<f32> = self.pixels.iter().map(|p| max(p[0], max(p[1], p[2]))).collect();
        let nearly_all = light.len() * 9 / 10;
        let brightest = *light.select_nth_unstable_by(nearly_all, f32::total_cmp).1;
        (BRIGHT / max(brightest, 0.01)).clamp(1.0, MOST_GAIN)
    }

    /// The picture, each of its pixels the middle of those drawn.
    fn made_smaller(&self) -> Rgba {
        let (width, height) = (self.width / FINER, self.height / FINER);
        let gain = self.gain();
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0; 3];
                for i in 0..FINER * FINER {
                    let p = self.pixels[(y * FINER + i / FINER) * self.width + x * FINER + i % FINER];
                    (0..3).for_each(|k| sum[k] += min(p[k] * gain, 1.0));
                }
                rgba.extend(sum.map(|s| (s / (FINER * FINER) as f32 * 255.0 + 0.5) as u8));
                rgba.push(255);
            }
        }
        Rgba { width: width as u32, height: height as u32, rgba }
    }
}

/// Up to eight pixels of a triangle.
struct Run {
    count: usize,
    at: [usize; 8],
    depth: [f32; 8],
    weights: [[f32; 3]; 8],
}

fn corners(model: &Model, part: &Part, camera: &Camera) -> Vec<Corner> {
    let place = |p: &crate::model::Point| match model.node(p.node) {
        Node::Bone(bone) => {
            let bind = &model.bones[bone].bind;
            (transform(bind, p.position), turn(bind, p.normal))
        }
        _ => (p.position, p.normal),
    };
    let corner = |p: &crate::model::Point| {
        let (at, normal) = place(p);
        Corner { at: camera.sees(at), place: at, normal: normal.unit(), uv: p.uv, alpha: p.alpha }
    };
    part.points.iter().map(corner).collect()
}

/// Draws the stage whose files of models are `models` (those with only textures too), `width` by `height`.
pub fn draw_stage<B: AsRef<[u8]>>(files: &[B], ground: Ground, width: u32, height: u32) -> Result<Rgba, &'static str> {
    let mut all = Costume::as_it_is(files);
    let scene = Scene::read(&files.iter().map(AsRef::as_ref).collect::<Vec<_>>());
    let mut own: Vec<Costume> = files.iter().map(|f| Costume::as_it_is(std::slice::from_ref(f))).collect();
    let (right, back) = (vec3(1.0, 0.0, 0.0), vec3(0.0, PITCH.sin(), PITCH.cos()));
    for file in &mut own {
        // (A texture of its own file's before one of the same name elsewhere.)
        let textures = &mut file.textures;
        for m in file.models.iter_mut().flat_map(|m| &mut m.materials) {
            for l in &mut m.layers {
                l.texture = textures.find(l.texture_name).or_else(|| all.textures.find(l.texture_name));
                if l.projection != Projection::Uv {
                    (l.axis_x, l.axis_y) = (right, back.cross(right));
                }
            }
        }
    }
    let seen = |field: f32| {
        let camera = Camera::on(ground, width as f32 / height as f32, field);
        let mut pieces = pieces(&own, &scene, &camera);
        pieces.sort_by(|a, b| (a.late, a.material.draw_order * i32::from(a.late)).cmp(&(b.late, b.material.draw_order * i32::from(b.late))).then(if a.late { b.away.total_cmp(&a.away) } else { a.away.total_cmp(&b.away) }));
        let mut canvas = Canvas::new(&camera, (width as usize * FINER, height as usize * FINER), field);
        pieces.iter().for_each(|p| canvas.piece(p));
        (!pieces.is_empty()).then_some(canvas)
    };
    let mut best = seen(FIELD).ok_or("nothing to draw in it")?;
    let usual = best.empty();
    for field in NARROWER {
        if best.empty() <= EMPTY {
            break;
        }
        // (A stage in the middle of nothing stays as it is.)
        best = seen(field).filter(|c| c.empty() < min(best.empty(), usual / 2.0)).unwrap_or(best);
    }
    Ok(best.made_smaller())
}

/// What `camera` sees of the models.
fn pieces<'m, 'a>(own: &'m [Costume<'a>], scene: &'m Scene, camera: &Camera) -> Vec<Piece<'m, 'a>> {
    let mut pieces: Vec<Piece> = Vec::new();
    for model in own.iter().flat_map(|f| &f.models) {
        for part in model.parts.iter().filter(|p| !p.triangles.is_empty() && model.bones.get(p.bone).is_none_or(|b| b.visible)) {
            let material = &model.materials[part.material];
            if material.cull == NEVER_DRAWN {
                continue;
            }
            let corners = corners(model, part, camera);
            let away = corners.iter().map(|c| c.at.z).sum::<f32>() / corners.len().max(1) as f32;
            pieces.push(Piece { material, lights: material.light_set.and_then(|n| scene.sets.get(n)), fog: material.fog.and_then(|n| scene.fogs.get(n)).filter(|f| f.is_there), part, corners, late: part.late, away });
        }
    }
    pieces
}
