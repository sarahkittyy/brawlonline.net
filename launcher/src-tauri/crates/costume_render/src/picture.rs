//! What each picture shows of the scene, and the pictures cut out of what is drawn.

use crate::draw::{Box, Picture};
use crate::mesh::Mesh;
use crate::pose::{Edges, Pose};
use crate::shade::View;
use crate::simd::{clamp01, max, min};
use crate::Rgba;

#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    fn width(&self) -> f32 {
        self.right - self.left
    }
    fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

/// Where the fighter, or its head, is in the scene.
pub fn bounds(mesh: &Mesh, pose: &Pose, head_only: bool) -> Rect {
    let triangles = if head_only { &mesh.head } else { &mesh.all };
    let view = View::of(pose);
    let mut r = Rect { left: 1e9, top: 1e9, right: -1e9, bottom: -1e9 };
    for i in triangles.corners.iter().flatten().map(|&i| i as usize) {
        if head_only && mesh.head_weight[i] < 0.5 {
            continue;
        }
        let d = mesh.positions[i] - view.eye;
        let zoom = pose.focal * pose.width / -d.dot(view.back);
        let (x, y) = (pose.width / 2.0 + d.dot(view.right) * zoom, pose.height / 2.0 - d.dot(view.up) * zoom);
        r = Rect { left: min(r.left, x), top: min(r.top, y), right: max(r.right, x), bottom: max(r.bottom, y) };
    }
    r
}

/// A head where the usual one is means the body fits too, however far its cape or sword reaches.
pub fn is_in_place(usual: &Edges, head: Rect) -> bool {
    let (width, height) = (usual[2] - usual[0], usual[3] - usual[1]);
    let shared_width = min(head.right, usual[2]) - max(head.left, usual[0]);
    let shared_height = min(head.bottom, usual[3]) - max(head.top, usual[1]);
    // (A hat or antenna sticks out one way, but a bigger head grows both ways.)
    let is_big = head.width() > 1.6 * width && head.height() > 1.6 * height;
    // (The face is not where it should be on a head that reaches far down.)
    let is_long = head.bottom - usual[3] > 0.65 * height;
    shared_width > 0.8 * width && shared_height > 0.8 * height && !is_big && !is_long
}

fn box_of(x: f32, y: f32, width: f32, height: f32) -> Box {
    Box { x: x as i32, y: y as i32, width: width as i32, height: height as i32 }
}

pub fn crop(c: &Edges) -> Box {
    box_of(c[0], c[1], c[2] - c[0], c[3] - c[1])
}

/// The pose's own crop, moved and zoomed to fit skins of another size.
pub fn fit_crop(c: &Edges, usual: &Edges, now: Rect) -> Box {
    let (width, height) = (c[2] - c[0], c[3] - c[1]);
    let zoom = max(now.width() / (usual[2] - usual[0]), now.height() / (usual[3] - usual[1]));
    let fits = now.left >= c[0] - 2.0 && now.right <= c[2] + 2.0 && now.top >= c[1] - 2.0;
    if zoom > 0.93 && zoom < 1.04 && fits {
        return crop(c);
    }
    let middle = (c[0] + c[2]) / 2.0 - (usual[0] + usual[2]) / 2.0;
    let (width, height) = (width * zoom, height * zoom);
    box_of((now.left + now.right) / 2.0 + middle * zoom - width / 2.0, now.top + (c[1] - usual[1]) * zoom, width, height)
}

/// Wide skins may run past the sides a little: fitting all of an ear or a hammer makes the rest tiny.
pub fn fit_body(c: &Edges, usual: &Edges, now: Rect) -> Box {
    let (width, height, usual_height) = (c[2] - c[0], c[3] - c[1], usual[3] - usual[1]);
    let all = fit_crop(c, usual, now);
    let zoom = max(now.height() / usual_height, 0.75 * now.width() / width);
    if zoom * width >= all.width as f32 {
        return all;
    }
    let middle = (c[0] + c[2]) / 2.0 - (usual[0] + usual[2]) / 2.0;
    let spare = usual_height * zoom - now.height();
    box_of(
        (now.left + now.right) / 2.0 + (middle - width / 2.0) * zoom,
        now.top + (c[1] - usual[1]) * zoom - spare / 2.0,
        width * zoom,
        height * zoom,
    )
}

/// An icon goes by the longest side, so that wide hair does not shrink the whole head.
pub fn fit_icon(c: &Edges, usual: &Edges, now: Rect) -> Box {
    let (longest, width) = (max(now.width(), now.height()), c[2] - c[0]);
    let by_length = width * longest / max(usual[2] - usual[0], usual[3] - usual[1]);
    let whole = longest * 1.08;
    let all = fit_crop(c, usual, now);
    // (Some usual icons cut off a long hat on purpose, so only closer ones have to hold the whole head.)
    let side = max(by_length, min(whole, max(width, all.width as f32)));
    if (side - all.width as f32).abs() < 2.0 {
        return all;
    }
    if side >= whole {
        return box_of((now.left + now.right - side) / 2.0, (now.top + now.bottom - side) / 2.0, side, side);
    }
    let zoom = side / width;
    let x = (c[0] + c[2] - usual[0] - usual[2]) * zoom;
    box_of((now.left + now.right + x - side) / 2.0, now.top + (c[1] - usual[1]) * zoom, side, side)
}

/// Averages each row down to `new_width` pixels of the `length` from `from`, and swaps rows with columns: twice, it
/// resizes both ways. Past its edges there is nothing.
fn shrink_rows<const N: usize>(pixels: &[[f32; N]], width: usize, height: usize, from: f32, length: f32, new_width: usize) -> Vec<[f32; N]> {
    let step = length / new_width as f32;
    let mut out = Vec::with_capacity(new_width * height);
    let mut weights: Vec<(usize, f32)> = Vec::new();
    for x in 0..new_width {
        let start = from + x as f32 * step;
        let end = start + step;
        weights.clear();
        weights.extend((start.floor() as i32..end.ceil() as i32).filter(|i| (0..width as i32).contains(i)).map(|i| {
            let shared = min(end, i as f32 + 1.0) - max(start, i as f32);
            (i as usize, max(0.0, shared) / step)
        }));
        for row in pixels.chunks_exact(width).take(height) {
            let mut sum = [0.0; N];
            for &(i, weight) in &weights {
                for (sum, v) in sum.iter_mut().zip(row[i]) {
                    *sum += v * weight;
                }
            }
            out.push(sum);
        }
    }
    out
}

fn resize<const N: usize>(pixels: &[[f32; N]], picture: &Picture, from: Rect, width: usize, height: usize) -> Vec<[f32; N]> {
    let turned = shrink_rows(pixels, picture.width, picture.height, from.left, from.width(), width);
    shrink_rows(&turned, picture.height, width, from.top, from.height(), height)
}

fn blur(pixels: &[[f32; 1]], width: usize, height: usize, sigma: f32) -> Vec<[f32; 1]> {
    let radius = ((sigma * 2.7).ceil() as i32).min(31);
    let weights: Vec<(i32, f32)> = (-radius..=radius).map(|i| (i, (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())).collect();
    let sum: f32 = weights.iter().map(|w| w.1).sum();
    let across = |pixels: &[[f32; 1]], width: usize, height: usize| -> Vec<[f32; 1]> {
        let at = |x: i32, y: usize| if (0..width as i32).contains(&x) { pixels[y * width + x as usize][0] } else { 0.0 };
        let one = |x: usize, y: usize| weights.iter().map(|&(i, w)| at(x as i32 + i, y) * w / sum).sum();
        (0..width).flat_map(|x| (0..height).map(move |y| (x, y))).map(|(x, y)| [one(x, y)]).collect()
    };
    across(&across(pixels, width, height), height, width)
}

/// `part` of a picture drawn of `whole`, as a picture of the size given.
pub fn cut_out(picture: &Picture, part: Box, whole: Box, zoom: f32, width: usize, height: usize) -> Rgba {
    let (left, top) = ((part.x - whole.x) as f32 * zoom, (part.y - whole.y) as f32 * zoom);
    let from = Rect { left, top, right: left + part.width as f32 * zoom, bottom: top + part.height as f32 * zoom };
    let pixels = resize(&picture.sheet.pixels, picture, from, width, height);
    let glow = picture.sheet.halo.as_ref().map(|halo| {
        let halo: Vec<[f32; 1]> = halo.iter().map(|&h| [h]).collect();
        let halo = resize(&halo, picture, from, width, height);
        let unit = width as f32 / part.width as f32;
        (blur(&halo, width, height, 1.55 * unit), blur(&halo, width, height, 6.2 * unit))
    });
    let mut rgba = Vec::with_capacity(width * height * 4);
    for (i, p) in pixels.iter().enumerate() {
        let alpha = clamp01(p[3]);
        let glow = glow.as_ref().map_or(0.0, |(inner, outer)| min(1.0, inner[i][0] * 1.1 + outer[i][0] * 0.3) * (1.0 - alpha));
        let full = alpha + glow;
        if full < 0.002 {
            rgba.extend([0; 4]);
            continue;
        }
        rgba.extend([0, 1, 2].map(|k| ((clamp01(min(alpha, p[k])) + glow) / full * 255.0 + 0.5) as u8));
        rgba.push((full * 255.0 + 0.5) as u8);
    }
    Rgba { width: width as u32, height: height as u32, rgba }
}

/// Solid black, and one pixel wide at the game's size (32).
pub fn add_outline(picture: &mut Rgba) {
    let (width, height) = (picture.width as i32, picture.height as i32);
    let edge = width / 32;
    let radius = edge + 1;
    let at = |x: i32, y: i32| ((y * width + x) * 4) as usize;
    for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        if x < edge || y < edge || x >= width - edge || y >= height - edge {
            picture.rgba[at(x, y) + 3] = 0;
        }
    }
    let alpha: Vec<f32> = picture.rgba.chunks_exact(4).map(|p| f32::from(p[3]) / 255.0).collect();
    for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        let mut line = 0.0;
        for v in (y - radius).max(0)..=(y + radius).min(height - 1) {
            for u in (x - radius).max(0)..=(x + radius).min(width - 1) {
                let distance = (((u - x) * (u - x) + (v - y) * (v - y)) as f32).sqrt();
                line = max(line, clamp01(edge as f32 + 1.0 - distance) * alpha[(v * width + u) as usize]);
            }
        }
        let own = alpha[(y * width + x) as usize];
        let full = own + line * (1.0 - own);
        let pixel = &mut picture.rgba[at(x, y)..][..4];
        if full <= 0.0 {
            pixel.fill(0);
            continue;
        }
        pixel[..3].iter_mut().for_each(|c| *c = (f32::from(*c) * own / full) as u8);
        pixel[3] = (full * 255.0 + 0.5) as u8;
    }
}
