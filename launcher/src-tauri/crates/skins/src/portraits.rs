//! A picture cut and scaled to the size it is kept in (docs/design/skins-library.md §5.1).

use crate::extra_slots::Image;
use costume_render::{BP, CSP, STC};

/// A part of a picture: its left and top, and its size.
#[derive(Debug, Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

/// How much of each source pixel the output pixel `i` of `n` takes, of `len` from `from`: the ones it covers,
/// or the two it is between; only those of the `size` there are, but whole at the edge of them.
fn weights(from: f32, len: f32, n: u32, i: u32, size: u32) -> Vec<(usize, f32)> {
    let step = len / n as f32;
    let middle = from + (i as f32 + 0.5) * step;
    let half = step.max(1.0) / 2.0;
    let (a, b) = (middle - half, middle + half);
    let mut out: Vec<(usize, f32)> = (a.floor().max(0.0) as i64..=(b.floor() as i64).min(i64::from(size) - 1))
        .map(|k| (k as usize, (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0) / (2.0 * half)))
        .filter(|w| w.1 > 0.0)
        .collect();
    if (0.0..=size as f32).contains(&middle) {
        let sum: f32 = out.iter().map(|w| w.1).sum();
        out.iter_mut().for_each(|w| w.1 /= sum);
    }
    out
}

/// `f` of a premultiplied picture as `w` x `h`; past its edges there is nothing.
fn framed(img: &Image, f: Frame, (w, h): (u32, u32)) -> Image {
    let columns: Vec<_> = (0..w).map(|i| weights(f.x, f.w, w, i, img.width)).collect();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let rows = weights(f.y, f.h, h, y, img.height);
        for column in &columns {
            let mut sum = [0f32; 4];
            for &(sy, wy) in &rows {
                for &(sx, wx) in column {
                    let at = (sy * img.width as usize + sx) * 4;
                    for (s, &v) in sum.iter_mut().zip(&img.rgba[at..at + 4]) {
                        *s += f32::from(v) * wx * wy;
                    }
                }
            }
            rgba.extend(sum.map(|s| s.round() as u8));
        }
    }
    Image { width: w, height: h, rgba }
}

/// The size the picture `kind` is kept in: twice the game's (online::pictures), the page shows them larger.
pub fn size_of(kind: &str) -> Option<(u32, u32)> {
    match kind {
        "csp" => Some(CSP),
        "stc" => Some(STC),
        "bp" => Some(BP),
        _ => None,
    }
}

/// The part of a picture at (left, top, width, height) as a picture of `size`; past its edges there is nothing.
pub fn part_of(img: &Image, (x, y, w, h): (f32, f32, f32, f32), size: (u32, u32)) -> Image {
    let mut img = img.clone();
    for p in img.rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * a + 127) / 255) as u8);
    }
    let mut out = framed(&img, Frame { x, y, w, h }, size);
    for p in out.rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]).max(1);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8);
    }
    out
}
