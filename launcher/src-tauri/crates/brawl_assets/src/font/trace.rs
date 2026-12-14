//! Iso-contour tracing of a coverage bitmap (marching squares with linear interpolation).
//!
//! The input is a coverage grid (0..1 per pixel). Contours are traced at `threshold` through the pixel centres,
//! producing closed polygons in pixel coordinates (x right, y down). All contours share one orientation rule, so outer
//! contours and holes come out with opposite winding; callers fix the global direction afterwards.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::{IndexMap, IndexSet};

use crate::js::{math_hypot, math_max, math_min};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub type Contour = Vec<Point>;

/// An edge of the sample grid: horizontal (i,j)-(i+1,j) ("h:i:j") or vertical (i,j)-(i,j+1) ("v:i:j").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Edge {
    vertical: bool,
    i: usize,
    j: usize,
}

/// Traces the `threshold` iso-line of `coverage` (row-major, `width` x `height`; a Float32Array). Pixels outside
/// the grid count as 0, so every contour is closed.
pub fn trace_contours(coverage: &[f32], width: usize, height: usize, threshold: f64) -> Vec<Contour> {
    // Sample grid with a 1-sample zero border: sample (i, j) is pixel (i - 1, j - 1), centred at (i - 0.5, j - 0.5).
    let sw = width + 2;
    let sh = height + 2;
    let sample = |i: usize, j: usize| -> f64 {
        if i < 1 || j < 1 || i - 1 >= width || j - 1 >= height {
            return 0.0;
        }
        // Past the end of the array is `undefined`: not inside, and NaN in the arithmetic.
        coverage.get((j - 1) * width + (i - 1)).map(|&v| v as f64).unwrap_or(f64::NAN)
    };
    let inside = |v: f64| v >= threshold;
    let mut points: IndexMap<Edge, Point> = IndexMap::new();
    let mut crossing = |key: Edge, ax: usize, ay: usize, va: f64, bx: usize, by: usize, vb: f64| -> Edge {
        points.entry(key).or_insert_with(|| {
            let t = if va == vb { 0.5 } else { math_min(1.0, math_max(0.0, (threshold - va) / (vb - va))) };
            let (ax, ay, bx, by) = (ax as f64, ay as f64, bx as f64, by as f64);
            Point { x: ax + (bx - ax) * t - 0.5, y: ay + (by - ay) * t - 0.5 }
        });
        key
    };
    let mut next: IndexMap<Edge, Edge> = IndexMap::new();
    for j in 0..sh - 1 {
        for i in 0..sw - 1 {
            let tl = sample(i, j);
            let tr = sample(i + 1, j);
            let br = sample(i + 1, j + 1);
            let bl = sample(i, j + 1);
            let corners = [inside(tl), inside(tr), inside(br), inside(bl)];
            let n = corners.iter().filter(|c| **c).count();
            if n == 0 || n == 4 {
                continue;
            }
            // Edges in clockwise order (image space): top, right, bottom, left. Edge k goes corner k -> corner k+1.
            let mut edge_key = |k: usize| -> Edge {
                match k {
                    0 => crossing(Edge { vertical: false, i, j }, i, j, tl, i + 1, j, tr),
                    1 => crossing(Edge { vertical: true, i: i + 1, j }, i + 1, j, tr, i + 1, j + 1, br),
                    2 => crossing(Edge { vertical: false, i, j: j + 1 }, i + 1, j + 1, br, i, j + 1, bl),
                    _ => crossing(Edge { vertical: true, i, j }, i, j + 1, bl, i, j, tl),
                }
            };
            // A crossing on edge k is an "exit" when corner k is inside, an "entry" otherwise.
            let mut cross: Vec<(usize, bool)> = Vec::new();
            for k in 0..4 {
                let a = corners[k];
                let b = corners[(k + 1) % 4];
                if a != b {
                    cross.push((k, !a));
                }
            }
            // Pair every entry with the next exit clockwise (inside corners lie between them), except for a saddle whose
            // centre is inside, where diagonal inside corners are joined by pairing with the previous exit instead.
            let saddle = n == 2 && corners[0] == corners[2];
            let centre_inside = inside((tl + tr + br + bl) / 4.0);
            let m = cross.len();
            for c in 0..m {
                if !cross[c].1 {
                    continue;
                }
                let exit = if saddle && centre_inside { cross[(c + m - 1) % m] } else { cross[(c + 1) % m] };
                let from = edge_key(cross[c].0);
                let to = edge_key(exit.0);
                next.insert(from, to);
            }
        }
    }
    let mut contours: Vec<Contour> = Vec::new();
    let mut visited: IndexSet<Edge> = IndexSet::new();
    for start in next.keys() {
        if visited.contains(start) {
            continue;
        }
        let mut contour: Contour = Vec::new();
        let mut cur = Some(*start);
        while let Some(c) = cur {
            if visited.contains(&c) {
                break;
            }
            visited.insert(c);
            contour.push(points[&c]);
            cur = next.get(&c).copied();
        }
        if contour.len() >= 3 {
            contours.push(contour);
        }
    }
    contours
}

/// Signed area (shoelace); positive = counter-clockwise in a y-up system.
pub fn signed_area(c: &[Point]) -> f64 {
    let mut a = 0.0;
    for i in 0..c.len() {
        let p = c[i];
        let q = c[(i + 1) % c.len()];
        a += p.x * q.y - q.x * p.y;
    }
    a / 2.0
}

/// Removes duplicate and (nearly) collinear points; `tolerance` is the max deviation in contour units.
pub fn simplify(c: &[Point], tolerance: f64) -> Contour {
    let mut pts: Vec<Point> = (0..c.len())
        .filter(|&i| {
            let p = c[i];
            let q = c[(i + 1) % c.len()];
            p.x != q.x || p.y != q.y
        })
        .map(|i| c[i])
        .collect();
    let mut changed = true;
    while changed && pts.len() > 3 {
        changed = false;
        let mut out: Vec<Point> = Vec::new();
        for i in 0..pts.len() {
            let prev = if !out.is_empty() { out[out.len() - 1] } else { pts[pts.len() - 1] };
            let p = pts[i];
            let nxt = pts[(i + 1) % pts.len()];
            let dx = nxt.x - prev.x;
            let dy = nxt.y - prev.y;
            let len = math_hypot(dx, dy);
            let dist = if len == 0.0 {
                math_hypot(p.x - prev.x, p.y - prev.y)
            } else {
                (dx * (p.y - prev.y) - dy * (p.x - prev.x)).abs() / len
            };
            // Drop p only if it lies within tolerance of the prev->next chord and between them.
            let along = if len == 0.0 { 0.0 } else { ((p.x - prev.x) * dx + (p.y - prev.y) * dy) / (len * len) };
            if dist <= tolerance && along > 0.0 && along < 1.0 && out.len() + (pts.len() - i - 1) >= 3 {
                changed = true;
                continue;
            }
            out.push(p);
        }
        pts = out;
    }
    pts
}
