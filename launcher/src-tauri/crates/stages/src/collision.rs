//! A stage's collisions (`MiscData[2]` and on): the lines fighters stand on and walk into, in objects that stand by
//! themselves or move with a bone of one of the stage's models.

use crate::pac::{Archive, MISC};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub model: String,
    pub bone: String,
}

/// One collision line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub floor: bool,
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Its place in [`Collisions::bound`]: the points are from that bone's place.
    pub bound: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Collisions {
    pub lines: Vec<Line>,
    /// The bones its moving objects hang on.
    pub bound: Vec<Binding>,
    /// Those of the objects whose points are the stage's: they move too when the bone does.
    pub loose: Vec<Binding>,
}

const HEAD: usize = 0x28;
const POINT: usize = 8;
const PLANE: usize = 0x10;
const OBJECT: usize = 0x6C;
/// An object's flag: its points are the stage's, not a bone's.
const INDEPENDENT: u16 = 2;

fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn count_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i16_at(b, at)?).ok()
}

fn offset_at(b: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)).ok()
}

fn name_at(b: &[u8], at: usize) -> Option<String> {
    let text = b.get(at..at + 0x20)?;
    Some(String::from_utf8_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())]).into_owned())
}

/// Adds the collision file `b` to `out`; None when it isn't one.
fn read_one(b: &[u8], out: &mut Collisions) -> Option<()> {
    let (points, planes, objects) = (count_at(b, 0)?, count_at(b, 2)?, count_at(b, 4)?);
    let (points_at, planes_at, objects_at) = (offset_at(b, 8)?, offset_at(b, 12)?, offset_at(b, 16)?);
    let fits = points_at == HEAD && planes_at >= HEAD + points * POINT && objects_at >= planes_at + planes * PLANE && b.len() >= objects_at + objects * OBJECT;
    if !fits {
        return None;
    }
    let point = |i: i16| {
        let at = points_at + usize::try_from(i).ok().filter(|i| *i < points)? * POINT;
        let f = |at: usize| Some(f32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)).filter(|v| v.is_finite());
        Some((f(at)?, f(at + 4)?))
    };
    let mut lines: Vec<Option<Line>> = Vec::with_capacity(planes);
    for i in 0..planes {
        let at = planes_at + i * PLANE;
        let kind = u16::from_be_bytes(b.get(at + 0x0C..at + 0x0E)?.try_into().ok()?);
        let ends = point(i16_at(b, at)?).zip(point(i16_at(b, at + 2)?));
        lines.push(ends.map(|(from, to)| Line { floor: kind & 0xF == 1, from, to, bound: None }));
    }
    for i in 0..objects {
        let at = objects_at + i * OBJECT;
        let flags = u16::from_be_bytes(b.get(at + 0x10..at + 0x12)?.try_into().ok()?);
        let bone = Binding { model: name_at(b, at + 0x2C)?, bone: name_at(b, at + 0x4C)? };
        if bone.model.is_empty() {
            continue;
        }
        if flags & INDEPENDENT != 0 {
            out.loose.push(bone);
            continue;
        }
        let n = out.bound.iter().position(|o| *o == bone).unwrap_or_else(|| {
            out.bound.push(bone);
            out.bound.len() - 1
        });
        let first = count_at(b, at)?;
        for l in lines.iter_mut().skip(first).take(count_at(b, at + 2)?).flatten() {
            l.bound = Some(n);
        }
    }
    out.lines.extend(lines.into_iter().flatten());
    Some(())
}

/// All of a stage's collisions, the points of moving objects from their bones.
pub fn read(stage: &Archive) -> Collisions {
    let mut out = Collisions::default();
    for e in stage.entries.iter().filter(|e| e.kind == MISC && (2..10).contains(&e.index)) {
        if let Some(data) = e.unpacked() {
            let _ = read_one(&data, &mut out);
        }
    }
    out
}

impl Collisions {
    /// The lines where they are with every bone at rest: `place` puts a point of a bone's in the stage.
    pub fn at_rest(&self, place: impl Fn(&Binding, (f32, f32)) -> Option<(f32, f32)>) -> Vec<Line> {
        let one = |l: &Line| {
            let bone = &self.bound[l.bound?];
            Some(Line { from: place(bone, l.from)?, to: place(bone, l.to)?, ..*l })
        };
        self.lines.iter().map(|l| one(l).unwrap_or(*l)).collect()
    }
}

fn from_line(p: (f32, f32), l: &Line) -> f32 {
    let (dx, dy) = (l.to.0 - l.from.0, l.to.1 - l.from.1);
    let long = dx * dx + dy * dy;
    let t = if long == 0.0 { 0.0 } else { (((p.0 - l.from.0) * dx + (p.1 - l.from.1) * dy) / long).clamp(0.0, 1.0) };
    (p.0 - l.from.0 - t * dx).hypot(p.1 - l.from.1 - t * dy)
}

/// How far `a` goes from `b` at the worst place, looked for up to `most`.
pub fn farthest(a: &[Line], b: &[Line], most: f32) -> f32 {
    let mut worst = 0f32;
    for l in a {
        for p in [l.from, l.to, ((l.from.0 + l.to.0) / 2.0, (l.from.1 + l.to.1) / 2.0)] {
            // (A floor is only near a floor.)
            worst = worst.max(b.iter().filter(|o| o.floor == l.floor).map(|o| from_line(p, o)).fold(f32::INFINITY, f32::min));
            if worst > most {
                return worst;
            }
        }
    }
    worst
}

/// How far the two are apart at the worst place, looked for up to `most`.
pub fn distance(a: &[Line], b: &[Line], most: f32) -> f32 {
    if a.is_empty() || b.is_empty() {
        return f32::INFINITY;
    }
    farthest(a, b, most).max(farthest(b, a, most))
}
