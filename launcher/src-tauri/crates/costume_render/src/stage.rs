//! A stage drawn from its models as the game's camera sees it, for its picture on the stage select. Not the fighters'
//! drawing: these are lit by what is painted on them more than by lights, go on to the horizon, and are see-through in
//! many layers, so each part is drawn over the last as the console does it.

use crate::clear::{cleared, Left, Place, Shape};
use crate::combiner::{is_kept, run_stages_with, sample_layers, Colour8};
use crate::costume::Costume;
use crate::material::{Dye, Material, Projection, NEVER_DRAWN};
use crate::model::{Model, Part, DYE_SLOT, UV_SLOTS};
use crate::motion::Stance;
use crate::scene::{Fog, Lights, Scene};
use crate::simd::{clamp01, max, min, splat, F8};
use crate::vec3::{vec3, Vec3, Vec3x8};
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
/// More empty than this, a picture is looked at again.
const MUCH: f32 = 0.2;
/// The stage itself (what is about so near as the fighters) is made this bright where it is darker, but its darkest no more
/// than by this power.
const SEEN: f32 = 0.24;
const MOST_LIFT: f32 = 0.55;
const ABOUT: f32 = 70.0;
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

/// A line of the ground, from left to right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floor {
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// A platform that fighters can drop through.
    pub thin: bool,
    /// It hangs on something that can move.
    pub moves: bool,
}

/// Where a point is to the camera, and what it carries.
#[derive(Clone, Copy)]
pub(crate) struct Corner {
    /// Right, up and away from the camera.
    pub at: Vec3,
    /// Where it is on the stage.
    pub place: Vec3,
    normal: Vec3,
    uv: [f32; UV_SLOTS],
    alpha: f32,
    /// Its own colour under the stage's lights.
    light: [f32; 3],
}

impl Corner {
    #[cfg(test)]
    pub fn at(place: Vec3, camera: &Camera) -> Corner {
        Corner { at: camera.sees(place), place, normal: Vec3::default(), uv: [0.0; UV_SLOTS], alpha: 1.0, light: [1.0; 3] }
    }

    fn between(&self, b: &Corner, t: f32) -> Corner {
        Corner {
            at: self.at + (b.at - self.at) * t,
            place: self.place + (b.place - self.place) * t,
            normal: self.normal + (b.normal - self.normal) * t,
            uv: std::array::from_fn(|i| self.uv[i] + (b.uv[i] - self.uv[i]) * t),
            alpha: self.alpha + (b.alpha - self.alpha) * t,
            light: std::array::from_fn(|i| self.light[i] + (b.light[i] - self.light[i]) * t),
        }
    }
}

pub(crate) struct Camera {
    eye: Vec3,
    /// Nothing nearer than this is drawn.
    pub near: f32,
    /// How much further back it is than with the usual field.
    back: f32,
    /// How far the fighters are.
    far: f32,
    up: Vec3,
    away: Vec3,
}

impl Camera {
    /// Sees all of `ground`, a picture `shape` times as wide as it is high.
    pub fn on(ground: Ground, shape: f32, field: f32) -> Camera {
        let (sin, cos) = PITCH.sin_cos();
        let (up, away) = (vec3(0.0, cos, -sin), vec3(0.0, -sin, -cos));
        let (width, height) = (max(ground.right - ground.left, 40.0), max(ground.top - ground.bottom, 10.0));
        // (Room above for a fighter, and below for what the ground stands on.)
        let half = max(width * 0.62 / shape, max(height * 0.62, width * 0.21));
        let middle = vec3((ground.left + ground.right) / 2.0, (ground.bottom + ground.top) / 2.0 + half * 0.05, 0.0);
        let far = half / (field / 2.0).tan();
        Camera { eye: middle - away * far, near: max(far - BEFORE, 2.0), back: far - half / (FIELD / 2.0).tan(), far, up, away }
    }

    pub fn sees(&self, p: Vec3) -> Vec3 {
        let d = p - self.eye;
        vec3(d.x, d.dot(self.up), d.dot(self.away))
    }
}

struct Canvas<'p> {
    width: usize,
    height: usize,
    focal: f32,
    near: f32,
    back: f32,
    far: f32,
    pixels: Vec<[f32; 4]>,
    /// One divided by how far it is.
    depth: Vec<f32>,
    /// Whether anything was drawn there.
    drawn: Vec<bool>,
    place: &'p Place,
}

/// A part of a model as it is drawn.
struct Piece<'m, 'a> {
    material: &'m Material<'a>,
    fog: Option<&'m Fog>,
    part: &'m Part,
    left: &'m Left,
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
    let far = clamp01((away - f.start) / max(f.end - f.start, 1.0));
    let much = match f.kind & 7 {
        4 => 1.0 - (-8.0 * far).exp2(),
        5 => 1.0 - (-8.0 * far * far).exp2(),
        6 => (-8.0 * (1.0 - far)).exp2(),
        7 => (-8.0 * (1.0 - far) * (1.0 - far)).exp2(),
        _ => far,
    };
    [0, 1, 2, 3].map(|k| if k < 3 { c[k] + (f.colour[k] - c[k]) * much } else { c[3] })
}

impl Canvas<'_> {
    fn new<'q>(camera: &Camera, (width, height): (usize, usize), field: f32, place: &'q Place) -> Canvas<'q> {
        let (count, focal) = (width * height, height as f32 / 2.0 / (field / 2.0).tan());
        Canvas { width, height, focal, near: camera.near, back: camera.back, far: camera.far, pixels: vec![[0.0, 0.0, 0.0, 1.0]; count], depth: vec![0.0; count], drawn: vec![false; count], place }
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
        let light: [F8; 3] = std::array::from_fn(|j| mix(&|c| c.light[j]));
        let alpha = m.light_alpha.map_or_else(|| if has_colours { mix(&|c| c.alpha) } else { splat(1.0) }, splat);
        let out: Colour8 = if m.stages.is_empty() { [light[0], light[1], light[2], alpha] } else { run_stages_with(m, &layers, &light, alpha) };
        let out = out.map(F8::clamp);
        for k in 0..run.count {
            let c = [0, 1, 2, 3].map(|j| out[j].0[k]);
            let place = || [0, 1, 2].iter().fold(Vec3::default(), |sum, &i| sum + t[i].place * run.weights[k][i]);
            if is_kept(m, c[3]) && !(p.left.is_cut && self.place.is_cut(place())) {
                let c = p.fog.map_or(c, |f| fogged(f, c, 1.0 / run.depth[k] - self.back));
                self.put(run.at[k], m, c, run.depth[k]);
            }
        }
    }

    fn piece(&mut self, p: &Piece) {
        for t in &p.left.triangles {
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

    /// The power its colours are lifted by, `gain` times brighter: less than one when the stage itself is hard to see.
    fn lift(&self, gain: f32) -> f32 {
        let near = self.pixels.iter().zip(&self.depth).filter(|(_, d)| **d * (self.far + ABOUT) > 1.0);
        let (sum, count) = near.fold((0.0, 0), |(sum, count), (p, _)| (sum + min(max(p[0], max(p[1], p[2])) * gain, 1.0), count + 1));
        // (Too little of it to say.)
        if count * 25 < self.pixels.len() {
            return 1.0;
        }
        let bright = (sum / count as f32).clamp(0.02, 1.0);
        if bright < SEEN { max(SEEN.ln() / bright.ln(), MOST_LIFT) } else { 1.0 }
    }

    /// The picture, each of its pixels the middle of those drawn.
    fn made_smaller(&self) -> Rgba {
        let (width, height) = (self.width / FINER, self.height / FINER);
        let gain = self.gain();
        let lift = self.lift(gain);
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0; 3];
                for i in 0..FINER * FINER {
                    let p = self.pixels[(y * FINER + i / FINER) * self.width + x * FINER + i % FINER];
                    // (All three as much, so that the colour stays.)
                    let bright = min(max(p[0], max(p[1], p[2])) * gain, 1.0);
                    let more = if lift < 1.0 && bright > 0.0 { gain * bright.powf(lift - 1.0) } else { gain };
                    (0..3).for_each(|k| sum[k] += min(p[k] * more, 1.0));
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

fn corners(model: &Model, stance: &Stance, part: &Part, camera: &Camera) -> Vec<Corner> {
    let corner = |p: &crate::model::Point| {
        let (at, normal) = stance.place(model, p);
        Corner { at: camera.sees(at), place: at, normal: normal.unit(), uv: p.uv, alpha: p.alpha, light: [1.0; 3] }
    };
    part.points.iter().map(corner).collect()
}

/// The colour of a corner under the lights of its material: the console lights those, and mixes what is between them.
fn lit(m: &Material, lights: Option<&Lights>, has_colours: bool, c: &Corner) -> [f32; 3] {
    let own: [f32; 3] = std::array::from_fn(|j| match m.dyed {
        Dye::No => m.base_colour[j],
        _ if has_colours => c.uv[DYE_SLOT + j],
        _ => 1.0,
    });
    let Some(lights) = lights.filter(|_| m.shaded) else { return own };
    let mut sum: [f32; 3] = std::array::from_fn(|j| m.ambient.map_or(own[j], |a| a[j]) * lights.ambient.map_or(1.0, |a| a[j]));
    for l in &lights.all {
        let bright = l.on(c.place, c.normal);
        (0..3).for_each(|j| sum[j] += l.colour[j] * bright);
    }
    std::array::from_fn(|j| own[j] * clamp01(sum[j]))
}

/// Draws the stage whose files of models are `files` (those with only textures too), `width` by `height`. `floors`: the
/// lines of its ground.
pub fn draw_stage<B: AsRef<[u8]>>(files: &[B], ground: Ground, floors: &[Floor], width: u32, height: u32) -> Result<Rgba, &'static str> {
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
    let stances: Vec<Vec<Stance>> = own.iter().zip(files).map(|(c, f)| c.models.iter().map(|m| Stance::of(f.as_ref(), m)).collect()).collect();
    let place = Place::new(ground, floors);
    let usual = Camera::on(ground, width as f32 / height as f32, FIELD);
    let models = || own.iter().flat_map(|f| &f.models).zip(stances.iter().flatten());
    let clear: Vec<Vec<Left>> = models()
        .map(|(model, stance)| {
            let shape = |part| Shape { corners: corners(model, stance, part, &usual), triangles: if stance.shows(part.bone) { &part.triangles } else { &[] }, cull: model.materials[part.material].cull };
            cleared(&model.parts.iter().map(shape).collect::<Vec<_>>(), &place, &usual)
        })
        .collect();
    let seen = |left: &[Vec<Left>], field: f32| {
        let camera = Camera::on(ground, width as f32 / height as f32, field);
        let mut pieces = pieces(&own, &stances, left, &scene, &camera);
        pieces.sort_by(|a, b| (a.late, a.material.draw_order * i32::from(a.late)).cmp(&(b.late, b.material.draw_order * i32::from(b.late))).then(if a.late { b.away.total_cmp(&a.away) } else { a.away.total_cmp(&b.away) }));
        let mut canvas = Canvas::new(&camera, (width as usize * FINER, height as usize * FINER), field, &place);
        pieces.iter().for_each(|p| canvas.piece(p));
        (!pieces.is_empty()).then_some(canvas)
    };
    let mut left = &clear;
    let all: Vec<Vec<Left>>;
    if seen(left, FIELD).is_none_or(|c| c.empty() > MUCH) {
        // (What was before the fighters was all there is behind them too, as a sheet of paper.)
        all = models().map(|(model, stance)| model.parts.iter().map(|p| Left { triangles: if stance.shows(p.bone) { p.triangles.clone() } else { Vec::new() }, is_cut: false }).collect()).collect();
        let empty = |l| seen(l, FIELD).map_or(1.0, |c| c.empty());
        if empty(&all) < empty(left) - MUCH {
            left = &all;
        }
    }
    let mut best = seen(left, FIELD).ok_or("nothing to draw in it")?;
    let usual = best.empty();
    for field in NARROWER {
        if best.empty() <= EMPTY {
            break;
        }
        // (A stage in the middle of nothing stays as it is.)
        best = seen(left, field).filter(|c| c.empty() < min(best.empty(), usual / 2.0)).unwrap_or(best);
    }
    Ok(best.made_smaller())
}

/// What `camera` sees of the models.
fn pieces<'m, 'a>(own: &'m [Costume<'a>], stances: &[Vec<Stance>], left: &'m [Vec<Left>], scene: &'m Scene, camera: &Camera) -> Vec<Piece<'m, 'a>> {
    let mut pieces: Vec<Piece> = Vec::new();
    for ((model, stance), left) in own.iter().flat_map(|f| &f.models).zip(stances.iter().flatten()).zip(left) {
        for (part, left) in model.parts.iter().zip(left).filter(|(_, l)| !l.triangles.is_empty()) {
            let material = &model.materials[part.material];
            if material.cull == NEVER_DRAWN {
                continue;
            }
            let lights = material.light_set.and_then(|n| scene.sets.get(n));
            let mut corners = corners(model, stance, part, camera);
            corners.iter_mut().for_each(|c| c.light = lit(material, lights, part.has_colours, c));
            let away = corners.iter().map(|c| c.at.z).sum::<f32>() / corners.len().max(1) as f32;
            pieces.push(Piece { material, fog: material.fog.and_then(|n| scene.fogs.get(n)).filter(|f| f.is_there), part, left, corners, late: part.late, away });
        }
    }
    pieces
}
