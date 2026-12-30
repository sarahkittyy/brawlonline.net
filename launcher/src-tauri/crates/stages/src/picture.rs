//! A stage's picture made of its file: where fighters stand on it, seen from the front.

use crate::collision::Line;
use crate::fit::Read;
use costume_render::{draw_stage, Floor, Ground};
use ppo_skins::extra_slots::Image;

/// Ground further apart than this is another piece.
const GAP: f32 = 1.0;
/// What of a wide ground is shown, from its middle: a street goes on to both sides.
const WIDEST: f32 = 240.0;
/// How far up platforms are shown.
const HIGHEST: f32 = 75.0;
/// For stages whose ground is all on moving parts.
const USUAL: Ground = Ground { left: -80.0, right: 80.0, bottom: 0.0, top: 40.0 };

/// The widest piece of ground, with the platforms above it.
fn main_ground(floors: &[Floor]) -> Option<Ground> {
    // Lines that touch are one piece.
    let mut pieces: Vec<Ground> = Vec::new();
    let mut lines: Vec<Ground> = floors
        .iter()
        .map(|f| Ground { left: f.from.0, right: f.to.0, bottom: f.from.1.min(f.to.1), top: f.from.1.max(f.to.1) })
        .filter(|l| [l.left, l.right, l.bottom, l.top].iter().all(|v| v.abs() < 5000.0))
        .collect();
    lines.sort_by(|a, b| a.left.total_cmp(&b.left));
    for l in lines {
        let touches = |p: &&mut Ground| l.left <= p.right + GAP && l.right > p.right && l.bottom <= p.top + GAP && l.top >= p.bottom - GAP;
        match pieces.iter_mut().find(touches) {
            Some(p) => *p = Ground { left: p.left, right: p.right.max(l.right), bottom: p.bottom.min(l.bottom), top: p.top.max(l.top) },
            None => pieces.push(l),
        }
    }
    let main = *pieces.iter().max_by(|a, b| (a.right - a.left).total_cmp(&(b.right - b.left)))?;
    let above = pieces.iter().filter(|p| p.right > main.left && p.left < main.right && (main.top..main.top + HIGHEST).contains(&p.top));
    let top = above.map(|p| p.top).fold(main.top, f32::max);
    let (middle, half) = ((main.left + main.right) / 2.0, ((main.right - main.left) / 2.0).min(WIDEST / 2.0));
    // (Of a slope that goes far down, where it is highest.)
    Some(Ground { left: middle - half, right: middle + half, bottom: main.bottom.max(top - HIGHEST), top })
}

fn floor(l: &Line) -> Floor {
    let (from, to) = if l.from.0 <= l.to.0 { (l.from, l.to) } else { (l.to, l.from) };
    Floor { from, to, thin: l.thin, moves: l.bound.is_some() || l.loose.is_some() }
}

/// Whether hardly anything is to be seen: one colour nearly all over.
fn is_plain(img: &Image) -> bool {
    let pixels = || img.rgba.as_chunks::<4>().0.iter();
    let mut most = std::collections::HashMap::new();
    pixels().for_each(|p| *most.entry([p[0] >> 4, p[1] >> 4, p[2] >> 4]).or_insert(0usize) += 1);
    let Some((of, _)) = most.into_iter().max_by_key(|m| m.1) else { return true };
    let other = pixels().filter(|p| (0..3).any(|i| p[i].abs_diff(of[i] << 4 | 8) > 28)).count();
    other * 100 < pixels().len() * 5
}

/// `read` drawn in each of `sizes`; `hidden`: the model files its place never shows.
pub fn drawn(read: &Read, hidden: Option<(i16, i16)>, sizes: &[(u32, u32)]) -> Result<Vec<Image>, String> {
    let floors: Vec<Floor> = read.ground().map(floor).collect();
    let ground = main_ground(&floors).unwrap_or(USUAL);
    let looks = read.looks(hidden);
    let one = |&(w, h): &(u32, u32)| draw_stage(&looks, ground, &floors, w, h).map(|p| Image { width: p.width, height: p.height, rgba: p.rgba });
    let all: Vec<Image> = sizes.iter().map(one).collect::<Result<_, _>>()?;
    if all.iter().any(is_plain) { Err("There is nothing to see.".into()) } else { Ok(all) }
}
