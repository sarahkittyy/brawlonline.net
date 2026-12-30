//! What of a stage is left out of its picture, because it hides where the fighters are: the game's camera is past it, or
//! it only comes by now and then. Judged by whole objects (triangles that touch), so that nothing is left in slices.

use crate::simd::{max, min};
use crate::stage::{Camera, Corner, Floor, Ground};
use crate::vec3::{vec3, Vec3};
use std::collections::HashMap;

/// An object is before the fighters when all of it is further front than this.
const FRONT: f32 = -4.0;
/// So much of the fighters' place is hidden by one that is left out: before them, or in the middle of them.
const HIDES: f32 = 0.05;
const HIDES_AMID: f32 = 0.12;
/// One that carries some of the ground stays, unless it hides so many times more.
const WORTH: f32 = 3.0;
/// A figure among them: so wide at most (of the ground), so thick at least, and no further back.
const FIGURE: (f32, f32, f32) = (0.4, 5.0, -30.0);
/// One painted on a sheet may be this wide.
const FLAT: f32 = 0.6;
/// A backdrop right behind them may come so far to the front.
const AMID: f32 = 4.0;
/// Of one they stand on (a house) the front is cut away when it hides so much.
const HIDES_ALL: f32 = 0.6;
/// What is cut away of it: what is so far before them.
const AHEAD: f32 = 14.0;
/// How far above the ground is looked at.
const STANDING: std::ops::Range<f32> = 3.0..45.0;
/// What carries a fighter is no further from the ground than this.
const CARRIES: f32 = 4.0;

const ACROSS: usize = 32;
const UP: usize = 12;

pub struct Place {
    ground: Ground,
    floors: Vec<Floor>,
}

impl Place {
    pub fn new(ground: Ground, floors: &[Floor]) -> Place {
        let near = |f: &&Floor| f.to.0 > f.from.0 && f.to.0 > ground.left && f.from.0 < ground.right;
        Place { ground, floors: floors.iter().filter(near).copied().collect() }
    }

    /// How high the ground is there.
    fn floor(&self, x: f32) -> f32 {
        let there = self.floors.iter().filter(|f| !f.thin && f.from.0 <= x && x <= f.to.0).map(|f| f.from.1 + (f.to.1 - f.from.1) * (x - f.from.0) / (f.to.0 - f.from.0));
        there.filter(|y| *y <= self.ground.top + STANDING.end).reduce(max).unwrap_or(self.ground.bottom)
    }

    /// Whether `p` is in what is cut away.
    pub fn is_cut(&self, p: Vec3) -> bool {
        p.z > AHEAD && p.y > self.floor(p.x) + STANDING.start
    }

    /// Places on the ground and the platforms, those that stay where they are when there are any.
    fn stood_on(&self) -> Vec<(f32, f32)> {
        let all_move = self.floors.iter().all(|f| f.moves);
        self.floors.iter().filter(|f| all_move || !f.moves).flat_map(|Floor { from: a, to: b, .. }| [0.1, 0.3, 0.5, 0.7, 0.9].map(|t| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t))).collect()
    }
}

/// A part of a model as [`cleared`] is given it, and what it is left with.
pub struct Shape<'a> {
    pub corners: Vec<Corner>,
    pub triangles: &'a [[u32; 3]],
    /// 1: seen from the front alone, 2: from the back.
    pub cull: i32,
}

pub struct Left {
    pub triangles: Vec<[u32; 3]>,
    /// What is before the fighters is to be cut away.
    pub is_cut: bool,
}

#[derive(Clone)]
struct Object {
    front: f32,
    back: f32,
    left: f32,
    right: f32,
    low: f32,
    high: f32,
    /// Of the fighters' place, what it is before, and what it is before or right behind.
    hidden: [bool; ACROSS * UP],
    backed: [bool; ACROSS * UP],
    /// Which of the places that are stood on it has.
    carries: Vec<bool>,
}

impl Object {
    fn with(mut self, o: &Object) -> Object {
        (self.front, self.high, self.right) = (max(self.front, o.front), max(self.high, o.high), max(self.right, o.right));
        (self.back, self.low, self.left) = (min(self.back, o.back), min(self.low, o.low), min(self.left, o.left));
        let add = |to: &mut [bool], from: &[bool]| to.iter_mut().zip(from).for_each(|(t, f)| *t |= f);
        add(&mut self.hidden, &o.hidden);
        add(&mut self.backed, &o.backed);
        add(&mut self.carries, &o.carries);
        self
    }
}

fn is_figure(o: &Object, g: Ground) -> bool {
    o.right - o.left < (g.right - g.left) * FIGURE.0 && o.front - o.back > FIGURE.1 && o.back > FIGURE.2
}

fn top(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

/// `shapes`: the parts of one model.
pub fn cleared(shapes: &[Shape], place: &Place, camera: &Camera) -> Vec<Left> {
    // Points at one place are one, whichever parts they are of.
    let mut known: HashMap<[i32; 3], usize> = HashMap::new();
    let mut up: Vec<usize> = Vec::new();
    let ids: Vec<Vec<usize>> = shapes
        .iter()
        .map(|s| {
            let id = |c: &Corner| {
                let count = known.len();
                *known.entry([c.place.x, c.place.y, c.place.z].map(|v| (v * 20.0).round() as i32)).or_insert(count)
            };
            s.corners.iter().map(id).collect()
        })
        .collect();
    up.extend(0..known.len());
    for (s, ids) in shapes.iter().zip(&ids) {
        for t in s.triangles {
            let [a, b, c] = t.map(|i| top(&mut up, ids[i as usize]));
            up[b] = a;
            let c = top(&mut up, c);
            up[c] = a;
        }
    }

    let g = place.ground;
    let looks: Vec<(f32, f32)> = (0..ACROSS * UP)
        .map(|i| {
            let x = g.left + (g.right - g.left) * ((i % ACROSS) as f32 + 0.5) / ACROSS as f32;
            let high = STANDING.start + (STANDING.end - STANDING.start) * ((i / ACROSS) as f32 + 0.5) / UP as f32;
            let look = camera.sees(vec3(x, place.floor(x) + high, 0.0));
            (look.x / look.z, look.y / look.z)
        })
        .collect();
    let stood_on = place.stood_on();
    let mut objects: HashMap<usize, Object> = HashMap::new();
    for (s, ids) in shapes.iter().zip(&ids) {
        for t in s.triangles {
            let new = || Object { front: f32::MIN, back: f32::MAX, left: f32::MAX, right: f32::MIN, low: f32::MAX, high: f32::MIN, hidden: [false; ACROSS * UP], backed: [false; ACROSS * UP], carries: vec![false; stood_on.len()] };
            let o = objects.entry(top(&mut up, ids[t[0] as usize])).or_insert_with(new);
            let t = t.map(|i| &s.corners[i as usize]);
            for p in t.map(|c| c.place) {
                (o.front, o.back, o.left, o.right) = (max(o.front, p.z), min(o.back, p.z), min(o.left, p.x), max(o.right, p.x));
                (o.low, o.high) = (min(o.low, p.y), max(o.high, p.y));
            }
            let flat = t.map(|c| (c.place.x, c.place.z));
            for (&(x, y), carried) in stood_on.iter().zip(&mut o.carries).filter(|(_, c)| !**c) {
                *carried = within(flat, (x, 0.0)).is_some_and(|w| ((0..3).map(|i| t[i].place.y * w[i]).sum::<f32>() - y).abs() < CARRIES);
            }
            if t.iter().any(|c| c.at.z < camera.near) || t.iter().all(|c| c.place.z <= FIGURE.2) {
                continue;
            }
            let seen = t.map(|c| (c.at.x / c.at.z, c.at.y / c.at.z));
            let area = (seen[1].0 - seen[0].0) * (seen[2].1 - seen[0].1) - (seen[2].0 - seen[0].0) * (seen[1].1 - seen[0].1);
            if (s.cull == 1 && area < 0.0) || (s.cull == 2 && area > 0.0) {
                continue;
            }
            for ((look, hidden), backed) in looks.iter().zip(&mut o.hidden).zip(&mut o.backed).filter(|((_, h), _)| !**h) {
                if let Some(w) = within(seen, *look) {
                    let w: [f32; 3] = std::array::from_fn(|i| w[i] / t[i].at.z);
                    let depth = (0..3).map(|i| t[i].place.z * w[i]).sum::<f32>() / (w[0] + w[1] + w[2]);
                    *hidden = depth > AMID;
                    *backed |= depth > FIGURE.2;
                }
            }
        }
    }

    #[derive(PartialEq, Clone, Copy)]
    enum Fate {
        Stays,
        Goes,
        IsCut,
    }
    let fate = |o: &Object| {
        let share = |of: &[bool]| of.iter().filter(|h| **h).count() as f32 / of.len().max(1) as f32;
        let (hides, carries) = (share(&o.hidden), share(&o.carries));
        // (A sky goes all around.)
        let width = g.right - g.left;
        let is_amid = o.front - o.back < width * 1.5;
        let is_figure = is_figure(o, g) && share(&o.backed) >= HIDES;
        // (Rooted below: what the ground stands on.)
        let is_base = g.bottom - o.low > (o.high - g.bottom) * 1.3;
        // (A flat one, right where they stand.)
        let is_flat = o.right - o.left < width * FLAT && o.back > -AMID && o.front < AMID && share(&o.backed) >= HIDES;
        if carries == 0.0 && (is_figure || is_flat) && !is_base {
            Fate::Goes
        } else if hides > carries * WORTH && ((o.back > FRONT && hides >= HIDES) || (is_amid && hides >= HIDES_AMID)) {
            if is_base { Fate::IsCut } else { Fate::Goes }
        } else if hides >= HIDES_ALL {
            Fate::IsCut
        } else {
            Fate::Stays
        }
    };
    // (A figure can be of many pieces.)
    let whole = objects.values().fold(None, |all: Option<Object>, o| Some(all.map_or_else(|| o.clone(), |a| a.with(o))));
    let all_go = whole.is_some_and(|w| {
        is_figure(&w, g) && fate(&w) == Fate::Goes
    });
    let fates: HashMap<usize, Fate> = objects.iter().map(|(id, o)| (*id, if all_go { Fate::Goes } else { fate(o) })).collect();
    shapes
        .iter()
        .zip(&ids)
        .map(|(s, ids)| {
            let mut of = |t: &[u32; 3]| fates[&top(&mut up, ids[t[0] as usize])];
            let is_cut = s.triangles.iter().any(|t| of(t) == Fate::IsCut);
            Left { triangles: s.triangles.iter().filter(|t| of(t) != Fate::Goes).copied().collect(), is_cut }
        })
        .collect()
}

/// How much of each corner there is at `p`, when it is in the triangle.
fn within(t: [(f32, f32); 3], p: (f32, f32)) -> Option<[f32; 3]> {
    let (x1, y1, x2, y2) = (t[1].0 - t[0].0, t[1].1 - t[0].1, t[2].0 - t[0].0, t[2].1 - t[0].1);
    let area = x1 * y2 - x2 * y1;
    let (dx, dy) = (p.0 - t[0].0, p.1 - t[0].1);
    let (b, c) = ((dx * y2 - x2 * dy) / area, (x1 * dy - dx * y1) / area);
    (area.is_finite() && area.abs() > 1e-12 && b >= 0.0 && c >= 0.0 && b + c <= 1.0).then_some([1.0 - b - c, b, c])
}
