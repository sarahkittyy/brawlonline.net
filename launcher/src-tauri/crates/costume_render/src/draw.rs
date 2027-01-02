//! Draws the posed fighter: finds what each pixel shows, then its colour.

use crate::combiner::coverage;
use crate::material::Material;
use crate::mesh::{Mesh, Triangle, Triangles};
use crate::pose::Pose;
use crate::shade::{Hit, Scene, Sheet, View};
use crate::shadow::AreaLight;
use crate::simd::{max, min};
use std::cmp::Ordering;

/// A part of the scene, in the pose's own pixels.
#[derive(Debug, Clone, Copy)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub sheet: Sheet,
}

/// See-through pixels that wait until everything solid is drawn, the nearest first.
const MAX_VEILS: usize = 3;

#[derive(Debug, Clone, Copy, Default)]
struct Veil {
    /// Zero: there is none.
    inverse_depth: f32,
    alpha: f32,
    hit: Hit,
}

type Veils = Vec<[Veil; MAX_VEILS]>;

/// The points of the mesh in the picture.
struct Projected {
    x: Vec<f32>,
    y: Vec<f32>,
    /// Negative: behind the camera.
    inverse_depth: Vec<f32>,
}

fn project(scene: &Scene, part: Box, zoom: f32) -> Projected {
    let (mesh, view, pose) = (scene.mesh, &scene.view, scene.pose);
    let count = mesh.positions.len();
    let mut p = Projected { x: Vec::with_capacity(count), y: Vec::with_capacity(count), inverse_depth: Vec::with_capacity(count) };
    for (at, flat) in mesh.positions.iter().zip(&mesh.flat) {
        let d = *at - view.eye;
        let z = -d.dot(view.back);
        let flat = -(*flat - view.eye).dot(view.back);
        p.inverse_depth.push(if min(z, flat) < 0.1 { -1.0 } else { 1.0 / flat });
        p.x.push(pose.width * zoom / 2.0 + d.dot(view.right) * scene.focal / z - part.x as f32 * zoom);
        p.y.push(pose.height * zoom / 2.0 - d.dot(view.up) * scene.focal / z - part.y as f32 * zoom);
    }
    p
}

/// Something further away still ends up on top when it is drawn later and nothing blocks it.
fn is_drawn_over(behind: &Material, front: &Material) -> bool {
    behind.draw_order > front.draw_order && !behind.hides_later && !front.hides_later
}

/// Narrows `from..=to` to where `at + step * x` isn't negative. False: that is nowhere.
#[inline(always)]
fn clip(at: f32, step: f32, from: &mut f32, to: &mut f32) -> bool {
    if step > 0.0 {
        *from = max(*from, -at / step);
    } else if step < 0.0 {
        *to = min(*to, -at / step);
    } else if at < 0.0 {
        return false;
    }
    *from <= *to
}

struct Surfaces {
    depth: Vec<f32>,
    hits: Vec<Hit>,
    veils: Option<Veils>,
}

/// Finds the nearest surface of every pixel.
fn find_surfaces(scene: &Scene, p: &Projected, triangles: &Triangles, head_only: bool) -> Surfaces {
    let (mesh, width, height) = (scene.mesh, scene.width, scene.height);
    let mut out = Surfaces { depth: vec![0.0; width * height], hits: vec![Hit::default(); width * height], veils: None };
    let on_top = |a: &Veil, b: &Veil| {
        let of = |v: &Veil| &mesh.materials[triangles.materials[v.hit.triangle as usize]];
        match b.inverse_depth {
            0.0 => true,
            depth if a.inverse_depth <= depth => is_drawn_over(of(a), of(b)),
            _ => !is_drawn_over(of(b), of(a)),
        }
    };
    // (Mr. Game & Watch: the line around him is a larger figure, drawn first and without depth, and he goes over it.)
    let in_layers = mesh.materials.iter().any(|m| !m.hides_later && !m.blend);
    for (n, (t, material)) in triangles.iter().enumerate() {
        let m = &mesh.materials[material];
        let corner = t.map(|i| i as usize);
        let inverse = corner.map(|i| p.inverse_depth[i]);
        if inverse.iter().any(|&z| z < 0.0) {
            continue;
        }
        let (x0, y0) = (p.x[corner[0]], p.y[corner[0]]);
        let (x1, y1) = (p.x[corner[1]] - x0, p.y[corner[1]] - y0);
        let (x2, y2) = (p.x[corner[2]] - x0, p.y[corner[2]] - y0);
        let (z1, z2) = (inverse[1] - inverse[0], inverse[2] - inverse[0]);
        let area = x1 * y2 - x2 * y1;
        let one_sided = m.cull == 1 || m.cull == 2;
        if area.is_nan() || area.abs() < 1e-6 || (one_sided && area < 0.0) {
            continue;
        }
        let head = corner.map(|i| mesh.head_weight[i]);
        let crosses_neck = head_only && mesh.least_head(t) < 0.5;
        let left = ((x0 + min(0.0, min(x1, x2)) - 0.5).ceil() as i32).max(0);
        let right = ((x0 + max(0.0, max(x1, x2))) as i32).min(width as i32 - 1);
        let top = ((y0 + min(0.0, min(y1, y2)) - 0.5).ceil() as i32).max(0);
        let bottom = ((y0 + max(0.0, max(y1, y2))) as i32).min(height as i32 - 1);
        if left > right {
            continue;
        }
        let per_area = 1.0 / area;
        let (b_dx, c_dx) = (y2 * per_area, -y1 * per_area);
        for y in top..=bottom {
            let (fx, fy) = (left as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
            let (mut from, mut to) = (0.0, (right - left) as f32);
            let (b_row, c_row) = ((fx * y2 - x2 * fy) * per_area, (x1 * fy - fx * y1) * per_area);
            if !clip(b_row, b_dx, &mut from, &mut to)
                || !clip(c_row, c_dx, &mut from, &mut to)
                || !clip(1.0 - b_row - c_row, -b_dx - c_dx, &mut from, &mut to)
            {
                continue;
            }
            for k in from.ceil() as usize..=to as usize {
                let (b, c) = (b_row + b_dx * k as f32, c_row + c_dx * k as f32);
                let q = inverse[0] + b * z1 + c * z2;
                let at = y as usize * width + left as usize + k;
                let over = (in_layers && out.depth[at] > 0.0).then(|| &mesh.materials[triangles.materials[out.hits[at].triangle as usize]]).and_then(|there| match there.draw_order.cmp(&m.draw_order) {
                    Ordering::Less if !there.hides_later => Some(true),
                    Ordering::Greater if !m.hides_later => Some(false),
                    _ => None,
                });
                if !over.unwrap_or(m.over_all || q > out.depth[at]) {
                    continue;
                }
                let (b, c) = (b * inverse[1] / q, c * inverse[2] / q);
                if crosses_neck && head[0] * (1.0 - b - c) + head[1] * b + head[2] * c < 0.5 {
                    continue;
                }
                let hit = Hit { triangle: n as u32, b, c };
                if m.cutout {
                    let alpha = coverage(mesh, m, t, b, c);
                    if alpha < 0.02 {
                        continue;
                    }
                    if alpha < 0.97 || m.additive {
                        let veils = out.veils.get_or_insert_with(|| vec![Default::default(); width * height]);
                        let mut veil = Veil { inverse_depth: q, alpha, hit };
                        for other in &mut veils[at] {
                            if veil.inverse_depth != 0.0 && on_top(&veil, other) {
                                std::mem::swap(&mut veil, other);
                            }
                        }
                        continue;
                    }
                }
                out.depth[at] = q;
                out.hits[at] = hit;
            }
        }
    }
    out
}

/// How many pixels each is from the nearest outline, where something further away shows.
fn measure_outline_distance(depth: &[f32], width: usize, height: usize) -> Vec<f32> {
    const DIAGONAL: f32 = 1.414;
    let mut distance = vec![0.0; width * height];
    let around = |at: usize, x: usize, y: usize| {
        let (left, right, up, down) = (x > 0, x + 1 < width, y > 0, y + 1 < height);
        let before = [
            left.then(|| (at - 1, 1.0)),
            up.then(|| (at - width, 1.0)),
            (up && left).then(|| (at - width - 1, DIAGONAL)),
            (up && right).then(|| (at - width + 1, DIAGONAL)),
        ];
        let after = [
            right.then(|| (at + 1, 1.0)),
            down.then(|| (at + width, 1.0)),
            (down && left).then(|| (at + width - 1, DIAGONAL)),
            (down && right).then(|| (at + width + 1, DIAGONAL)),
        ];
        (before, after)
    };
    let nearest = |distance: &[f32], from: [Option<(usize, f32)>; 4], best: f32| {
        from.into_iter().flatten().filter(|&(i, _)| depth[i] > 0.0).fold(best, |best, (i, step)| min(best, distance[i] + step))
    };
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let z = depth[at];
            if z <= 0.0 {
                continue;
            }
            let gap = z - 0.1 * z * z;
            let (before, after) = around(at, x, y);
            let at_edge = [before[0], before[1], after[0], after[1]].into_iter().flatten().any(|(i, _)| depth[i] < gap);
            distance[at] = nearest(&distance, before, if at_edge { 0.5 } else { 1e3 });
        }
    }
    for y in (0..height).rev() {
        for x in (0..width).rev() {
            let at = y * width + x;
            if depth[at] > 0.0 {
                distance[at] = nearest(&distance, around(at, x, y).1, distance[at]);
            }
        }
    }
    distance
}

fn draw_veils(scene: &Scene, materials: &[usize], mut veils: Veils, mut hits: Vec<Hit>, to: &mut Sheet) {
    let of = |hit: &Hit| &scene.mesh.materials[materials[hit.triangle as usize]];
    for ((all, solid), depth) in veils.iter_mut().zip(&hits).zip(&scene.depth) {
        for veil in all.iter_mut().filter(|v| *depth > 0.0 && v.inverse_depth != 0.0) {
            if is_drawn_over(of(solid), of(&veil.hit)) {
                veil.inverse_depth = 0.0;
            }
        }
    }
    let mut sheet = Sheet { pixels: vec![[0.0; 4]; veils.len()], halo: None };
    let mut shown = vec![0.0; veils.len()];
    for layer in (0..MAX_VEILS).rev() {
        for (at, all) in veils.iter().enumerate() {
            let veil = &all[layer];
            let seen = veil.inverse_depth > scene.depth[at];
            shown[at] = if seen { veil.inverse_depth } else { 0.0 };
            if seen {
                hits[at] = veil.hit;
            }
        }
        scene.shade_all(materials, &hits, &shown, &mut sheet);
        for (at, all) in veils.iter().enumerate().filter(|(at, _)| shown[*at] != 0.0) {
            let (to, colour, alpha) = (&mut to.pixels[at], &sheet.pixels[at], all[layer].alpha);
            let additive = of(&all[layer].hit).additive;
            for j in 0..3 {
                to[j] = min(1.0, to[j] * if additive { 1.0 } else { 1.0 - alpha } + colour[j] * alpha);
            }
            // (Added light only shows as much as it is bright.)
            let hides = if additive { alpha * max(colour[0], max(colour[1], colour[2])) } else { alpha };
            to[3] = to[3] * (1.0 - hides) + hides;
        }
    }
}

/// Soft fur sheets let light through, and hard edged ones only where they are clear.
fn casts_shadow(mesh: &Mesh, m: &Material, t: &Triangle) -> bool {
    const SPOTS: [[f32; 2]; 4] = [[0.33, 0.33], [0.1, 0.1], [0.8, 0.1], [0.1, 0.8]];
    if m.see_through || m.floats {
        return false;
    }
    if !m.cutout {
        return true;
    }
    let covered: f32 = SPOTS.iter().map(|s| coverage(mesh, m, t, s[0], s[1])).sum();
    covered >= if m.blend { 3.8 } else { 1.0 }
}

/// Draws `part` of the scene, `zoom` pixels to each of the pose's.
pub fn draw(mesh: &Mesh, pose: &Pose, head_only: bool, part: Box, zoom: f32, shadow_size: usize) -> Picture {
    let triangles = if head_only { &mesh.head } else { &mesh.all };
    let [width, height] = [part.width, part.height].map(|n| (n as f32 * zoom).round_ties_even() as usize);
    let has_halo = !head_only && triangles.materials.iter().any(|&m| mesh.materials[m].halo);
    let mut sheet = Sheet { pixels: vec![[0.0; 4]; width * height], halo: has_halo.then(|| vec![0.0; width * height]) };

    let casters: Vec<Triangle> = triangles.iter().filter(|(t, m)| casts_shadow(mesh, &mesh.materials[*m], t)).map(|(t, _)| *t).collect();
    let view = View::of(pose);
    let mut key_light = 0;
    for (i, light) in pose.lights.iter().enumerate() {
        let from_front = |l: &crate::pose::Light| l.to.dot(view.back) * l.colour[0];
        if light.casts_shadow && from_front(light) > from_front(&pose.lights[key_light]) {
            key_light = i;
        }
    }
    let mut scene = Scene {
        pose,
        mesh,
        areas: AreaLight::of_pose(pose, mesh, &casters, shadow_size),
        triangles: &triangles.corners,
        view,
        width,
        height,
        key_light,
        focal: pose.focal * pose.width * zoom,
        depth: Vec::new(),
        outline_distance: Vec::new(),
    };
    let found = find_surfaces(&scene, &project(&scene, part, zoom), triangles, head_only);
    scene.depth = found.depth;
    scene.outline_distance = measure_outline_distance(&scene.depth, width, height);
    scene.shade_all(&triangles.materials, &found.hits, &scene.depth, &mut sheet);
    if let Some(veils) = found.veils {
        draw_veils(&scene, &triangles.materials, veils, found.hits, &mut sheet);
    }
    Picture { width, height, sheet }
}
