//! The models of a costume posed and put together, each triangle split in four so that curves are round.

use crate::costume::Costume;
use crate::material::{Dye, Material, Projection, NEVER_DRAWN};
use crate::model::{Bone, Model, Node, Part, DYE_SLOT, UV_SLOTS};
use crate::pose::Actor;
use crate::simd::{clamp01, max, min};
use crate::tables::TABLES;
use crate::texture::Pixels;
use crate::vec3::{transform, turn, vec3, Matrix, Vec3};
use std::collections::HashMap;

pub type Triangle = [u32; 3];

struct Edge {
    low: u32,
    high: u32,
    middle: u32,
}

/// Triangles and the material of each.
#[derive(Default)]
pub struct Triangles {
    pub corners: Vec<Triangle>,
    pub materials: Vec<usize>,
}

impl Triangles {
    fn push(&mut self, t: Triangle, material: usize) {
        self.corners.push(t);
        self.materials.push(material);
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Triangle, usize)> {
        self.corners.iter().zip(self.materials.iter().copied())
    }
}

#[derive(Default)]
pub struct Mesh<'a> {
    pub materials: Vec<Material<'a>>,
    pub all: Triangles,
    /// Those of the head.
    pub head: Triangles,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Where the game has them, which decides what is in front.
    pub flat: Vec<Vec3>,
    /// Where the hair a point is of starts.
    starts: Vec<Vec3>,
    pub head_weight: Vec<f32>,
    loose_weight: Vec<f32>,
    pub uvs: Vec<[f32; UV_SLOTS]>,
    edges: Vec<Edge>,
}

/// A model's bones as the pose has them.
struct Posed {
    bones: Vec<Matrix>,
    hidden: Vec<bool>,
    loose: Vec<bool>,
    in_head: Vec<bool>,
}

/// Parts are hidden by a bone's number or its name.
fn is_hidden(actor: &Actor, bone: &Bone) -> bool {
    // (Stand-ins that only cast the game's shadow.)
    bone.name.starts_with(b"Shd")
        || actor.hide.iter().any(|hide| match hide.parse::<i32>() {
            Ok(number) => number == bone.index,
            Err(_) => hide.as_bytes() == bone.name,
        })
}

/// Where a bone is before it is posed. Some skins have a bone at one place in their matrices and at another in its
/// own numbers (a head four units up): the game goes by the numbers.
fn place_on_parent(model: &Model, bone: &Bone, rest: Vec3) -> Vec3 {
    const FAR: f32 = 0.05;
    let place = bone.parent.map_or(rest, |p| transform(&model.bones[p].bind, bone.place));
    let gap = place - rest;
    if gap.dot(gap) > FAR * FAR { place } else { rest }
}

fn pose_bones(actor: &Actor, model: &Model) -> Posed {
    let count = model.bones.len();
    let mut posed = Posed { bones: Vec::with_capacity(count), hidden: Vec::new(), loose: Vec::new(), in_head: vec![false; count] };
    for bone in &model.bones {
        let parent = bone.parent.map(|p| posed.bones[p]);
        let change = actor.bones.iter().rfind(|b| b.name.as_bytes() == bone.name);
        let mut m: Matrix = std::array::from_fn(|i| {
            let (row, k) = (i / 4, i % 4);
            match (k, change, parent) {
                (3, ..) => 0.0,
                (_, Some(change), _) => change.turn[row * 3 + k],
                (_, None, Some(parent)) => parent[i],
                _ => f32::from(u8::from(row == k)),
            }
        });
        let rest = vec3(bone.bind[3], bone.bind[7], bone.bind[11]);
        let mut at = parent.map_or(rest, |p| transform(&p, place_on_parent(model, bone, rest)));
        if let Some(change) = change {
            at = at + change.shift;
        }
        let origin = at - turn(&m, rest);
        (m[3], m[7], m[11]) = (origin.x, origin.y, origin.z);
        posed.bones.push(m);
        let hidden = is_hidden(actor, bone) || bone.parent.is_some_and(|p| posed.hidden[p]);
        posed.hidden.push(hidden);
        let loose = actor.loose.iter().any(|l| l.as_bytes() == bone.name) || bone.parent.is_some_and(|p| posed.loose[p]);
        posed.loose.push(loose);
    }
    posed
}

/// A skin keeps its normal face unless its posed one is made of the same materials.
fn pick_faces(actor: &Actor, model: &Model, hidden: &mut [bool]) {
    let mut picked = Vec::new();
    for face in &actor.faces {
        let (Some(normal), Some(posed)) = (model.find_bone(&face.normal), model.find_bone(&face.posed)) else { return };
        let parts_of = |bone: usize| model.parts.iter().filter(move |p| p.bone == bone && !p.triangles.is_empty());
        let same = parts_of(posed).all(|p| parts_of(normal).any(|n| n.material == p.material));
        if !model.bones[posed].visible || !same || parts_of(posed).next().is_none() {
            return;
        }
        picked.push((normal, posed));
    }
    for (normal, posed) in picked {
        hidden[normal] = true;
        hidden[posed] = false;
    }
}

fn is_shown(model: &Model, part: &Part, hidden: &[bool]) -> bool {
    !part.triangles.is_empty() && model.bones.get(part.bone).is_none_or(|b| b.visible && !hidden[part.bone])
}

/// Which bones are the head's. Some models hang the head on a bone further down, so it climbs until it has something.
fn find_head(actor: &Actor, model: &Model, posed: &mut Posed) {
    let mut used = vec![false; model.bones.len()];
    for part in model.parts.iter().filter(|p| is_shown(model, p, &posed.hidden)) {
        for point in &part.points {
            match model.node(point.node) {
                Node::Bone(bone) => used[bone] = true,
                Node::Blend(blend) => blend.iter().filter(|w| w.1 > 0.5).filter_map(|w| w.0).for_each(|bone| used[bone] = true),
                Node::None => {}
            }
        }
    }
    let mut head = model.find_bone(&actor.head_bone);
    for _ in 0..4 {
        let Some(at) = head else { return };
        let mut found = false;
        for (i, bone) in model.bones.iter().enumerate() {
            posed.in_head[i] = (i == at || bone.parent.is_some_and(|p| posed.in_head[p])) && !posed.loose[i];
            found |= posed.in_head[i] && used[i];
        }
        if found {
            return;
        }
        head = model.bones[at].parent;
    }
}

fn aim_eyes(actor: &Actor, materials: &mut [Material]) {
    for look in &actor.looks {
        for m in materials.iter_mut().filter(|m| m.name == look.material.as_bytes()) {
            let Some(layer) = m.layers.get_mut(look.layer).filter(|l| l.projection == Projection::Uv) else { continue };
            (layer.scale, layer.shift, layer.turn_cos, layer.turn_sin) = (look.scale, look.shift, 1.0, 0.0);
            if !m.stages.is_empty() && look.layer == 0 {
                m.simple = false;
            }
        }
    }
}

fn use_costume_colours(costume: &Costume, materials: &mut [Material], number: i64) {
    for m in materials {
        for which in 0..3 {
            if let Some(colour) = costume.colour(m.name, which as i64, number) {
                for (to, c) in m.registers[(which + 1) * 4..].iter_mut().zip(colour) {
                    *to = TABLES.paint(TABLES.linear[usize::from(c)]);
                }
            }
        }
    }
}

/// A reflection that turns white at the very edge is meant to look like it glows.
fn has_bright_edge(t: &Pixels) -> bool {
    let sum: u32 = (0..256)
        .map(|i| {
            let (sin, cos) = (i as f32 * 0.0245437).sin_cos();
            let (x, y) = ((0.5 + 0.488 * cos) * t.width as f32, (0.5 + 0.488 * sin) * t.height as f32);
            t.rgba[y as usize * t.width + x as usize][..3].iter().map(|&c| u32::from(c)).sum::<u32>()
        })
        .sum();
    sum > 200 * 256 * 3
}

fn prepare_material<'a>(costume: &mut Costume<'a>, m: &mut Material<'a>, part: &Part) {
    let tests_alpha = m.alpha_test & 0xFF0000 != 0x3F0000;
    let mut has_alpha = false;
    let used = if m.simple { 1 } else { m.layers.len() };
    for layer in m.layers.iter_mut().take(used) {
        if layer.texture.is_none() {
            layer.texture = costume.textures.find(layer.texture_name);
        }
        let Some(texture) = &layer.texture else { continue };
        has_alpha |= texture.has_alpha;
        m.halo |= layer.projection != Projection::Uv && has_bright_edge(texture);
    }
    m.cutout = (m.blend && (!m.simple || has_alpha)) || (tests_alpha && has_alpha);
    let painted_on = || part.points.iter().any(|p| p.uv[DYE_SLOT..].iter().any(|&c| c < 0.96 * m.full_light));
    if m.dyed == Dye::Maybe && m.uses_light && painted_on() {
        m.dyed = Dye::Yes;
        m.simple = false;
    }
}

/// Stickers share their points with what they are stuck to, and have to curve the same way or they sink in.
fn find_sticker_normals(model: &Model, sticker: &Part, hidden: &[bool]) -> Option<Vec<Vec3>> {
    const NEAR: f32 = 0.02;
    const LEAST: f32 = 0.7;
    // The points near a place, by the cube of that size it is in.
    let cube = |v: Vec3| [v.x, v.y, v.z].map(|c| (c / NEAR).floor() as i32);
    let mut places: HashMap<([i32; 3], i32), Vec<(Vec3, Vec3)>> = HashMap::new();
    for part in model.parts.iter().filter(|p| p.material != sticker.material && is_shown(model, p, hidden)) {
        for p in &part.points {
            places.entry((cube(p.position), p.node)).or_default().push((p.position, p.normal));
        }
    }
    let mut differs = false;
    let mut normals = Vec::with_capacity(sticker.points.len());
    for a in &sticker.points {
        let [x, y, z] = cube(a.position);
        let of = a.normal.unit();
        let mut best = (LEAST, a.normal);
        for i in 0..27 {
            let around = [x.saturating_add(i % 3 - 1), y.saturating_add(i / 3 % 3 - 1), z.saturating_add(i / 9 - 1)];
            for &(position, normal) in places.get(&(around, a.node)).into_iter().flatten() {
                let gap = a.position - position;
                if gap.x.abs() < NEAR && gap.y.abs() < NEAR && gap.z.abs() < NEAR {
                    let same = of.dot(normal.unit());
                    if same > best.0 {
                        best = (same, normal);
                    }
                }
            }
        }
        if best.0 == LEAST {
            return None;
        }
        differs |= best.0 < 0.995;
        normals.push(best.1);
    }
    differs.then_some(normals)
}

/// Where two halves of a model meet, each side curves its own way: the edges of both, in either direction.
struct Seam {
    ends: [Vec3; 2],
    sum: Vec3,
    count: f32,
}

fn is_same_place(a: Vec3, b: Vec3) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3 && (a.z - b.z).abs() < 1e-3
}

impl<'a> Mesh<'a> {
    fn add_point(&mut self, position: Vec3, flat: Vec3, normal: Vec3, start: Vec3, head: f32, loose: f32, uv: [f32; UV_SLOTS]) -> u32 {
        self.positions.push(position);
        self.flat.push(flat);
        self.normals.push(normal);
        self.starts.push(start);
        self.head_weight.push(head);
        self.loose_weight.push(loose);
        self.uvs.push(uv);
        self.positions.len() as u32 - 1
    }

    fn place_points(&mut self, actor: &Actor, model: &Model, posed: &Posed, part: &Part, sticker: Option<&[Vec3]>, shift: Vec3) {
        for (i, point) in part.points.iter().enumerate() {
            let mut position = point.position;
            let mut normal = sticker.map_or(point.normal, |s| s[i]);
            let (mut in_head, mut loose, mut strand) = (0.0, 0.0, None);
            match model.node(point.node) {
                Node::Bone(bone) => {
                    let (bind, m) = (&model.bones[bone].bind, &posed.bones[bone]);
                    position = transform(m, transform(bind, position));
                    normal = turn(m, turn(bind, normal));
                    in_head = f32::from(u8::from(posed.in_head[bone]));
                    loose = f32::from(u8::from(posed.loose[bone]));
                    strand = posed.loose[bone].then_some(bone);
                }
                Node::Blend(blend) if !blend.is_empty() => {
                    let (mut sum, mut normal_sum, mut most) = (Vec3::default(), Vec3::default(), 0.0);
                    for &(bone, weight) in blend {
                        let Some(bone) = bone else { continue };
                        sum = sum + transform(&posed.bones[bone], position) * weight;
                        normal_sum = normal_sum + turn(&posed.bones[bone], normal) * weight;
                        if posed.in_head[bone] {
                            in_head += weight;
                        }
                        if posed.loose[bone] {
                            loose += weight;
                            if weight > most {
                                (most, strand) = (weight, Some(bone));
                            }
                        }
                    }
                    (position, normal) = (sum, normal_sum);
                }
                _ => {}
            }
            let normal = turn(&actor.placement, normal).unit();
            let at = transform(&actor.placement, position) + if sticker.is_some() { normal * 0.004 } else { shift };
            let start = strand.map_or(at, |bone| {
                let bind = &model.bones[bone].bind;
                transform(&actor.placement, transform(&posed.bones[bone], vec3(bind[3], bind[7], bind[11])))
            });
            self.add_point(at, at, normal, start, in_head, loose, point.uv);
        }
    }

    fn add_midpoint(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (a as usize, b as usize);
        let (pa, pb, na, nb) = (self.positions[a], self.positions[b], self.normals[a], self.normals[b]);
        let middle = (pa + pb) * 0.5;
        // A real curve leans gently and as much at both ends, while straight sides lean where they meet a corner.
        let (rise_a, rise_b) = ((middle - pa).dot(na), (middle - pb).dot(nb));
        let rise = if rise_a * rise_b <= 0.0 {
            0.0
        } else if rise_a.abs() < rise_b.abs() {
            rise_a
        } else {
            rise_b
        };
        let half = middle - pa;
        let lean = rise.abs() / max(half.dot(half).sqrt(), 1e-6);
        let rise = rise * 0.25 * clamp01((0.5 - lean) / 0.12);
        let mean = |v: &[f32]| (v[a] + v[b]) / 2.0;
        self.add_point(
            middle - (na + nb) * rise,
            (self.flat[a] + self.flat[b]) * 0.5,
            (na + nb).unit(),
            (self.starts[a] + self.starts[b]) * 0.5,
            mean(&self.head_weight),
            mean(&self.loose_weight),
            std::array::from_fn(|i| (self.uvs[a][i] + self.uvs[b][i]) / 2.0),
        )
    }

    fn split_triangles(&mut self, part: &Part, first_point: u32, material: usize, flip: bool) {
        const PIECES: [[usize; 3]; 4] = [[0, 3, 5], [3, 1, 4], [5, 4, 2], [3, 4, 5]];
        let mut middles: HashMap<(u32, u32), u32> = HashMap::with_capacity(part.triangles.len() * 2);
        for t in &part.triangles {
            let [a, b, c] = t.map(|i| first_point + i);
            let corners = if flip { [a, c, b] } else { [a, b, c] };
            let in_head = corners.iter().any(|&i| self.head_weight[i as usize] > 0.5);
            let sides = [0, 1, 2].map(|k| {
                let (a, b) = (corners[k], corners[(k + 1) % 3]);
                let (low, high) = (a.min(b), a.max(b));
                if let Some(&middle) = middles.get(&(low, high)) {
                    return middle;
                }
                let middle = self.add_midpoint(a, b);
                middles.insert((low, high), middle);
                self.edges.push(Edge { low, high, middle });
                middle
            });
            let id = [corners[0], corners[1], corners[2], sides[0], sides[1], sides[2]];
            for piece in PIECES {
                let t = piece.map(|k| id[k]);
                self.all.push(t, material);
                if in_head {
                    self.head.push(t, material);
                }
            }
        }
    }

    /// Brings the new points of two halves that meet back together.
    pub fn close_seams(&mut self) {
        let place = |v: Vec3| [v.x, v.y, v.z].map(|c| (c * 500.0).round_ties_even() as i32);
        let mut seams: Vec<Seam> = Vec::new();
        let mut at_place: HashMap<[[i32; 3]; 2], Vec<usize>> = HashMap::with_capacity(self.edges.len());
        let mut seam_of = Vec::with_capacity(self.edges.len());
        for edge in &self.edges {
            let (a, b) = (self.positions[edge.low as usize], self.positions[edge.high as usize]);
            let mut key = [place(a), place(b)];
            key.sort_unstable();
            let here = at_place.entry(key).or_default();
            let same = |s: &Seam| {
                let [c, d] = s.ends;
                (is_same_place(c, a) && is_same_place(d, b)) || (is_same_place(c, b) && is_same_place(d, a))
            };
            let at = here.iter().copied().find(|&i| same(&seams[i])).unwrap_or_else(|| {
                here.push(seams.len());
                seams.push(Seam { ends: [a, b], sum: Vec3::default(), count: 0.0 });
                seams.len() - 1
            });
            seams[at].sum = seams[at].sum + self.positions[edge.middle as usize];
            seams[at].count += 1.0;
            seam_of.push(at);
        }
        for (edge, at) in self.edges.iter().zip(seam_of) {
            self.positions[edge.middle as usize] = seams[at].sum * (1.0 / seams[at].count);
        }
    }

    /// Hair left out of the icon closes up where it starts instead of being sliced.
    pub fn close_loose_ends(&mut self) {
        for i in 0..self.positions.len() {
            let loose = self.loose_weight[i];
            if loose > 0.0 {
                let start = self.starts[i] * loose;
                self.positions[i] = self.positions[i] * (1.0 - loose) + start;
                self.flat[i] = self.flat[i] * (1.0 - loose) + start;
                self.head_weight[i] += loose;
            }
        }
    }

    /// Adds the costume's model `which` as the pose has it.
    pub fn add_model(&mut self, costume: &mut Costume<'a>, which: usize, actor: &Actor, number: i64) {
        // (Taken out, as its textures are read into the costume meanwhile.)
        let model = std::mem::replace(&mut costume.models[which], Model::empty());
        let first_material = self.materials.len();
        let mut materials = model.materials.clone();
        aim_eyes(actor, &mut materials);
        if !actor.paints.is_empty() {
            use_costume_colours(costume, &mut materials, number);
        }
        let p = &actor.placement;
        let mirrored = vec3(p[0], p[4], p[8]).cross(vec3(p[1], p[5], p[9])).dot(vec3(p[2], p[6], p[10])) < 0.0;
        let mut posed = pose_bones(actor, &model);
        pick_faces(actor, &model, &mut posed.hidden);
        find_head(actor, &model, &mut posed);

        for part in model.parts.iter().filter(|p| is_shown(&model, p, &posed.hidden)) {
            let m = &mut materials[part.material];
            // (An alpha test that nothing passes: it is there for its depth alone.)
            let no_colour = m.alpha_test >> 16 == 0;
            if m.cull == NEVER_DRAWN || no_colour || actor.omit.iter().any(|o| o.as_bytes() == m.name) {
                continue;
            }
            let mut shift = Vec3::default();
            for paint in actor.paints.iter().filter(|p| p.material.as_bytes() == m.name) {
                m.painted = true;
                let own = costume.colour(m.name, 0, number);
                m.base_colour = own.map_or(paint.colour, |c| c.map(|c| TABLES.linear[usize::from(c)]));
                shift = paint.shift;
            }
            prepare_material(costume, m, part);
            let sticker = if m.cutout && !m.painted { find_sticker_normals(&model, part, &posed.hidden) } else { None };
            // (Small eyes that float over the skin would leave a shadow in the shape of the sheet they are on.)
            m.floats |= part.triangles.len() <= 8 && m.cutout && !m.blend;
            let flip = (m.cull == 1) != mirrored;
            let first_point = self.positions.len() as u32;
            self.place_points(actor, &model, &posed, part, sticker.as_deref(), shift);
            self.split_triangles(part, first_point, first_material + part.material, flip);
        }
        self.materials.append(&mut materials);
        costume.models[which] = model;
    }

    /// For a costume without a head of its own: all of it is.
    pub fn all_is_head(&mut self) {
        self.head = Triangles { corners: self.all.corners.clone(), materials: self.all.materials.clone() };
        self.head_weight.fill(1.0);
    }

    /// Between a triangle's corners, `b` towards its second and `c` towards its third.
    #[inline(always)]
    pub fn uv_at(&self, t: &Triangle, b: f32, c: f32) -> [f32; UV_SLOTS] {
        let a = 1.0 - b - c;
        let [ua, ub, uc] = t.map(|i| &self.uvs[i as usize]);
        std::array::from_fn(|k| ua[k] * a + ub[k] * b + uc[k] * c)
    }

    /// How much of the head's a triangle is where it is least.
    pub fn least_head(&self, t: &Triangle) -> f32 {
        t.iter().map(|&i| self.head_weight[i as usize]).fold(f32::MAX, min)
    }
}
