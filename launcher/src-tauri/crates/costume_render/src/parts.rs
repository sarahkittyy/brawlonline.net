//! Single parts of a costume's model, for a costume made anew that keeps some of the game's own.

use crate::bytes::Bytes;
use crate::model::{Model, Node};
use crate::texture::Wrap;
use crate::vec3::{transform, turn, Vec3};

/// A part of a model as it stands when nothing moves it.
pub struct StillPart {
    /// Its being shown shows the part.
    pub shown_by: usize,
    /// The picture on it, and how that goes on past its edges, as the game counts it.
    pub texture: String,
    pub wrap: [u32; 2],
    pub points: Vec<StillPoint>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct StillPoint {
    pub place: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Bones and how much of each.
    pub weights: Vec<(usize, f32)>,
}

/// The parts the bone `name` shows in the model at `at` of a BRRES, each with its first picture alone.
pub fn shown_by(brres: &[u8], at: usize, name: &str) -> Vec<StillPart> {
    let Some(model) = Model::read(Bytes(brres), at as i64) else { return Vec::new() };
    let Some(bone) = model.find_bone(name) else { return Vec::new() };
    let whole = |v: Vec3| [v.x, v.y, v.z];
    let kept = model.parts.iter().filter(|p| p.bone == bone);
    kept.filter_map(|p| {
        let layer = model.materials.get(p.material)?.layers.first()?;
        let points = p.points.iter().map(|q| {
            // (The points of one bone are kept as they are to that bone.)
            let (place, normal, weights) = match model.node(q.node) {
                Node::Bone(b) => (transform(&model.bones[b].bind, q.position), turn(&model.bones[b].bind, q.normal), vec![(b, 1.0)]),
                Node::Blend(all) => (q.position, q.normal, all.iter().filter_map(|w| Some((w.0?, w.1))).collect()),
                Node::None => return None,
            };
            Some(StillPoint { place: whole(place), normal: whole(normal), uv: [q.uv[0], q.uv[1]], weights })
        });
        Some(StillPart {
            shown_by: bone,
            texture: String::from_utf8_lossy(layer.texture_name).into_owned(),
            wrap: layer.wrap.map(|w| match w {
                Wrap::Clamp => 0,
                Wrap::Repeat => 1,
                Wrap::Mirror => 2,
            }),
            points: points.collect::<Option<_>>()?,
            triangles: p.triangles.clone(),
        })
    })
    .collect()
}
