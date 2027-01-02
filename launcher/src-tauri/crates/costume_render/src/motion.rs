//! Where a stage's models are at the first frame of their own animations (CHR0), and which of their bones show (VIS0).
//! At rest what comes by now and then stands in the middle of the stage.

use crate::bytes::Bytes;
use crate::model::{Model, Node, Point};
use crate::vec3::{transform, turn, vec3, Matrix, Vec3};

const UNMOVED: Matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

/// `a` after `b`.
fn after(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|i| {
        let (row, k) = (i / 4 * 4, i % 4);
        (0..3).map(|j| a[row + j] * b[j * 4 + k]).sum::<f32>() + if k == 3 { a[row + 3] } else { 0.0 }
    })
}

/// None: it flattens.
fn undone(m: &Matrix) -> Option<Matrix> {
    let [a, b, c] = [0, 4, 8].map(|r| vec3(m[r], m[r + 1], m[r + 2]));
    let size = a.dot(b.cross(c));
    if size.abs() < 1e-12 || !size.is_finite() {
        return None;
    }
    let [x, y, z] = [b.cross(c), c.cross(a), a.cross(b)].map(|v| v * (1.0 / size));
    let moved = vec3(m[3], m[7], m[11]);
    let row = |f: fn(Vec3) -> f32| [f(x), f(y), f(z), -(f(x) * moved.x + f(y) * moved.y + f(z) * moved.z)];
    let rows = [row(|v| v.x), row(|v| v.y), row(|v| v.z)];
    Some(std::array::from_fn(|i| rows[i / 4][i % 4]))
}

/// Scaled, then turned (degrees, about x first), then moved.
fn placed(s: [f32; 3], r: [f32; 3], t: [f32; 3]) -> Matrix {
    let [(sx, cx), (sy, cy), (sz, cz)] = r.map(|d| d.to_radians().sin_cos());
    [
        cy * cz * s[0], (sx * sy * cz - cx * sz) * s[1], (cx * sy * cz + sx * sz) * s[2], t[0],
        cy * sz * s[0], (sx * sy * sz + cx * cz) * s[1], (cx * sy * sz - sx * cz) * s[2], t[1],
        -sy * s[0], sx * cy * s[1], cx * cy * s[2], t[2],
    ]
}

/// The first of the key frames at `at`.
fn first(b: Bytes, at: i64, format: i32) -> f32 {
    match format {
        1 => (b.i32(at + 16) >> 12 & 0xFFF) as f32 * b.f32(at + 8) + b.f32(at + 12),
        2 => b.u16(at + 18) as f32 * b.f32(at + 8) + b.f32(at + 12),
        3 => b.f32(at + 12),
        4 => b.u8(at + 8) as f32 * b.f32(at) + b.f32(at + 4),
        5 => b.u16(at + 8) as f32 * b.f32(at) + b.f32(at + 4),
        _ => b.f32(at),
    }
}

/// Where the CHR0's bone at `at` is on its parent; `own`: its scale, turn and place when nothing moves it.
fn moved(b: Bytes, at: i64, own: [[f32; 3]; 3]) -> Matrix {
    let flags = b.i32(at + 4);
    let mut value_at = at + 8;
    let formats = [flags >> 25 & 3, flags >> 27 & 7, flags >> 30 & 3];
    let [s, r, t] = [0, 1, 2].map(|part| {
        if flags >> (22 + part) & 1 == 0 {
            // (Not in the file: as the model has it, or nothing.)
            let nothing = if part == 0 { 1.0 } else { 0.0 };
            return if flags >> (7 + part) & 1 == 1 { own[part] } else { [nothing; 3] };
        }
        let is_one = flags >> (4 + part) & 1 == 1;
        let mut out = [0.0; 3];
        for (axis, value) in out.iter_mut().enumerate().take(if is_one { 1 } else { 3 }) {
            *value = if flags >> (13 + part * 3 + axis) & 1 == 1 { b.f32(value_at) } else { first(b, at + b.offset(value_at), formats[part]) };
            value_at += 4;
        }
        if is_one { [out[0]; 3] } else { out }
    });
    placed(s, r, t)
}

/// The animation of the model `name` in the BRRES `b`: the one with its name, else the first whose name starts so.
fn animation(b: Bytes, folder: &[u8], tag: &[u8; 4], name: &[u8]) -> Option<i64> {
    let root = i64::from(b.u16(12)) + 8;
    let all: Vec<(&[u8], i64)> = b.group(root).filter(|(kind, _)| kind.starts_with(folder)).flat_map(|(_, g)| b.group(g)).filter(|(_, at)| b.has_tag(*at, tag)).collect();
    let named = all.iter().find(|(n, _)| *n == name).or_else(|| all.iter().find(|(n, _)| !name.is_empty() && n.starts_with(name)));
    named.map(|(_, at)| *at)
}

/// Where each bone of `model` is at the first frame of the CHR0 at `chr`.
fn started(b: Bytes, chr: i64, model: &Model) -> Vec<Matrix> {
    let tracks: Vec<(&[u8], i64)> = b.group(chr + b.offset(chr + 0x10)).collect();
    let mut now: Vec<Matrix> = Vec::with_capacity(model.bones.len());
    for (i, bone) in model.bones.iter().enumerate() {
        let parent = bone.parent.filter(|p| *p < i);
        let over = parent.map_or(UNMOVED, |p| now[p]);
        let track = tracks.iter().find(|(n, _)| *n == bone.name);
        let own = [bone.scale, bone.turned, [bone.place.x, bone.place.y, bone.place.z]];
        let on_parent = track.map(|(_, at)| moved(b, *at, own));
        let at_rest = || parent.map_or(Some(bone.bind), |p| Some(after(&undone(&model.bones[p].bind)?, &bone.bind)));
        now.push(on_parent.or_else(at_rest).map_or(bone.bind, |m| after(&over, &m)));
    }
    now
}

/// Where each bone of the MDL0 at `model` of the BRRES `file` is in the stage, in the model's order, at the first frame of its
/// animation: the one of its name, or the file's first that moves one of its bones. Rows of x, y and z axis and middle.
pub fn bones_at_start(file: &[u8], model: usize) -> Option<Vec<[f32; 12]>> {
    let b = Bytes(file);
    let at = i64::try_from(model).ok()?;
    let name = b.text(at + b.offset(at + if b.i32(at + 8) >= 10 { 0x48 } else { 0x3C }));
    let mut model = Model::read(b, at)?;
    model.name = name;
    // (The game goes by a bone's own numbers, not by the matrix its maker left.)
    for i in 0..model.bones.len() {
        let bone = &model.bones[i];
        let own = placed(bone.scale, bone.turned, [bone.place.x, bone.place.y, bone.place.z]);
        model.bones[i].bind = bone.parent.filter(|p| *p < i).map_or(own, |p| after(&model.bones[p].bind, &own));
    }
    let moves_it = |chr: &i64| b.group(chr + b.offset(chr + 0x10)).any(|(n, _)| model.bones.iter().any(|bone| bone.name == n));
    let any = || {
        let root = i64::from(b.u16(12)) + 8;
        let all: Vec<i64> = b.group(root).filter(|(kind, _)| kind.starts_with(b"AnmChr")).flat_map(|(_, g)| b.group(g)).map(|(_, at)| at).filter(|at| b.has_tag(*at, b"CHR0")).collect();
        all.into_iter().find(moves_it)
    };
    let chr = animation(b, b"AnmChr", b"CHR0", name).filter(moves_it).or_else(any);
    Some(chr.map_or_else(|| model.bones.iter().map(|bone| bone.bind).collect(), |chr| started(b, chr, &model)))
}

/// A model at the first frame of its animation.
pub struct Stance {
    /// What each bone does to the points that go by the bind pose; None: as they are.
    by_bone: Vec<Option<Matrix>>,
    shows: Vec<bool>,
}

impl Stance {
    pub fn of(file: &[u8], model: &Model) -> Stance {
        let b = Bytes(file);
        let mut shows: Vec<bool> = model.bones.iter().map(|bone| bone.visible).collect();
        if let Some(vis) = animation(b, b"AnmVis", b"VIS0", model.name) {
            for (name, at) in b.group(vis + b.offset(vis + 0x10)) {
                let flags = b.i32(at + 4);
                let is_shown = if flags & 2 != 0 { flags & 1 == 1 } else { b.u8(at + 8) & 0x80 != 0 };
                model.bones.iter().zip(&mut shows).filter(|(bone, _)| bone.name == name).for_each(|(_, s)| *s = is_shown);
            }
        }
        let mut by_bone = vec![None; model.bones.len()];
        if let Some(chr) = animation(b, b"AnmChr", b"CHR0", model.name) {
            for ((by, is), bone) in by_bone.iter_mut().zip(started(b, chr, model)).zip(&model.bones) {
                *by = undone(&bone.bind).map(|back| after(&is, &back));
            }
        }
        Stance { by_bone, shows }
    }

    pub fn shows(&self, bone: usize) -> bool {
        self.shows.get(bone).is_none_or(|s| *s)
    }

    /// Where a point is, and which way it faces.
    pub fn place(&self, model: &Model, p: &Point) -> (Vec3, Vec3) {
        let by = |bone: usize, at: Vec3, normal: Vec3| self.by_bone.get(bone).copied().flatten().map_or((at, normal), |m| (transform(&m, at), turn(&m, normal)));
        match model.node(p.node) {
            Node::Bone(bone) => {
                let bind = &model.bones[bone].bind;
                by(bone, transform(bind, p.position), turn(bind, p.normal))
            }
            Node::Blend(all) => {
                let sum: f32 = all.iter().map(|(_, much)| much).sum();
                if sum < 0.01 {
                    return (p.position, p.normal);
                }
                let start = (Vec3::default(), Vec3::default());
                all.iter().fold(start, |(at, normal), (bone, much)| {
                    let one = bone.map_or((p.position, p.normal), |b| by(b, p.position, p.normal));
                    (at + one.0 * (much / sum), normal + one.1 * (much / sum))
                })
            }
            Node::None => (p.position, p.normal),
        }
    }
}
