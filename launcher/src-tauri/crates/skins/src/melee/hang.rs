//! Hangs a Melee costume's mesh on Brawl's skeleton of the same fighter.
//!
//! A costume holds no animations, only a mesh and the joints it follows, so nothing has to be animated again. Melee's
//! own table says which joint is which part of the body, and Brawl's bones of the same parts have the same names. Each
//! joint's share of the mesh goes to the bone of its name, turned along the limb and stretched to its length; joints
//! without a name (fingers' ends, cloth) go with the nearest one above them that has one.

use super::dat::{Body, Joint, Part};
use super::fighters::MeleeFighter;
use super::maths::{cross, dot, length, minus, unit, Mat, Vec3};
use std::collections::HashMap;

pub struct Bone {
    pub name: String,
    /// Where it stands.
    pub bind: Mat,
}

/// A point on Brawl's skeleton.
pub struct Hung {
    pub place: Vec3,
    pub normal: Vec3,
    /// Bones and how much of each: most first, one in all.
    pub weights: Vec<(usize, f32)>,
}

/// Along which the body's parts lie: each limb from its bone to the next one's.
const LIMBS: [(&str, &str); 14] = [
    ("HipN", "WaistN"), ("WaistN", "BustN"), ("BustN", "NeckN"), ("NeckN", "HeadN"), ("LShoulderJ", "LArmJ"), ("LArmJ", "LHandN"),
    ("RShoulderJ", "RArmJ"), ("RArmJ", "RHandN"), ("LLegJ", "LKneeJ"), ("LKneeJ", "LFootJ"), ("RLegJ", "RKneeJ"), ("RKneeJ", "RFootJ"),
    ("LFootJ", "LToeN"), ("RFootJ", "RToeN"),
];
/// Parts that move the whole fighter or hold another: no mesh stands by them.
const NOT_BODY: [&str; 2] = ["ThrowN", "TransN2"];
/// The smallest share of a point a bone keeps.
const LEAST_WEIGHT: f32 = 0.03;
/// Weights go in steps of this: each other mix is one more matrix in the game's memory.
const WEIGHT_STEPS: f32 = 20.0;

pub struct Hanger {
    /// For each joint: its bone, and how a place in Melee's body becomes one in Brawl's.
    moves: Vec<(usize, Mat)>,
    turns: Vec<(usize, f32)>,
    pub named: usize,
}

/// Turns direction `u` into `v` by the shortest way.
fn turn_between(u: Vec3, v: Vec3) -> [Vec3; 3] {
    let (c, d) = (cross(u, v), dot(u, v));
    if d < -0.999 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let k = [[0.0, -c[2], c[1]], [c[2], 0.0, -c[0]], [-c[1], c[0], 0.0]];
    std::array::from_fn(|r| std::array::from_fn(|q| f32::from(u8::from(r == q)) + k[r][q] + (0..3).map(|i| k[r][i] * k[i][q]).sum::<f32>() / (1.0 + d)))
}

impl Hanger {
    pub fn new(fighter: &MeleeFighter, joints: &[Joint], bones: &[Bone]) -> Result<Hanger, String> {
        let bone_of: HashMap<&str, usize> = bones.iter().enumerate().map(|(i, b)| (b.name.as_str(), i)).collect();
        let mut names: Vec<Option<(&str, usize)>> = vec![None; joints.len()];
        let mut joint_of: HashMap<&str, usize> = HashMap::new();
        for (j, part) in fighter.joints.iter().enumerate().take(joints.len()) {
            let Some(part) = part.filter(|p| !NOT_BODY.contains(p)) else { continue };
            // (Melee has a helper joint before each shoulder, hip and ankle; Brawl has one for both.)
            let plain = part.strip_suffix('A').filter(|p| p.ends_with('J')).unwrap_or(part);
            if let Some((name, bone)) = bone_of.get_key_value(part).or(bone_of.get_key_value(plain)) {
                names[j] = Some((name, *bone));
                joint_of.insert(name, j);
            }
        }
        let named = joint_of.len();
        let tall = |ys: &mut dyn Iterator<Item = f32>| ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        let (low, high) = tall(&mut joint_of.values().map(|&j| joints[j].world.at()[1]));
        let (bone_low, bone_high) = tall(&mut joint_of.keys().map(|n| bones[bone_of[n]].bind.at()[1]));
        if named < 6 || high - low < 0.5 {
            return Err("The Melee costume's skeleton isn't its fighter's.".into());
        }
        let size = ((bone_high - bone_low) / (high - low)).clamp(0.3, 3.0);
        let mut moves: Vec<(usize, Mat)> = Vec::with_capacity(joints.len());
        for (j, joint) in joints.iter().enumerate() {
            let Some((name, bone)) = names[j] else {
                let root = [[size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size]];
                moves.push(joint.parent.map_or((0, Mat::about(root, [0.0; 3], [0.0; 3])), |p| moves[p]));
                continue;
            };
            let (from, to) = (joint.world.at(), bones[bone].bind.at());
            let mut turn = [[size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size]];
            let next = LIMBS.iter().find(|(a, _)| *a == name).and_then(|(_, b)| Some((joint_of.get(b)?, bone_of.get(b)?)));
            if let Some((&next_joint, &next_bone)) = next {
                let (u, v) = (minus(joints[next_joint].world.at(), from), minus(bones[next_bone].bind.at(), to));
                if length(u) > 0.5 * size.min(1.0) && length(v) > 0.3 {
                    let along = (length(v) / length(u)).clamp(0.6 * size, 1.6 * size);
                    let (u, v) = (unit(u), unit(v));
                    // Longer along the limb alone, then turned.
                    let stretch: [Vec3; 3] = std::array::from_fn(|r| std::array::from_fn(|c| size * f32::from(u8::from(r == c)) + (along - size) * u[r] * u[c]));
                    let t = turn_between(u, v);
                    turn = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| t[r][k] * stretch[k][c]).sum()));
                }
            }
            moves.push((bone, Mat::about(turn, from, to)));
        }
        Ok(Hanger { moves, named, turns: fighter.turns.clone() })
    }

    pub fn hang(&self, body: &Body, part: &Part) -> Vec<Hung> {
        // For each joint: from the place the file keeps to Brawl's.
        let paths: Vec<[Mat; 2]> = body
            .joints
            .iter()
            .zip(&self.moves)
            .enumerate()
            .map(|(number, (j, (_, m)))| {
                let (sin, cos) = self.turns.iter().find(|t| t.0 == number).map_or((0.0, 1.0), |t| t.1.sin_cos());
                let turned = Mat::about([[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]], [0.0; 3], [0.0; 3]);
                let whole = m.times(&j.world).times(&turned);
                [whole, whole.times(&j.unbind)]
            })
            .collect();
        part.points
            .iter()
            .map(|p| {
                let total: f32 = p.hangs.iter().map(|h| h.1).sum();
                let total = if total.abs() > 1e-6 { total } else { 1.0 };
                let (mut place, mut normal) = ([0.0; 3], [0.0; 3]);
                let mut weights: Vec<(usize, f32)> = Vec::new();
                for &(joint, weight) in &p.hangs {
                    let weight = weight / total;
                    let path = &paths[joint][usize::from(p.blended)];
                    let (at, facing) = (path.point(p.place), path.normal(p.normal));
                    for k in 0..3 {
                        place[k] += weight * at[k];
                        normal[k] += weight * facing[k];
                    }
                    let bone = self.moves[joint].0;
                    match weights.iter_mut().find(|w| w.0 == bone) {
                        Some(w) => w.1 += weight,
                        None => weights.push((bone, weight)),
                    }
                }
                Hung { place, normal: unit(normal), weights: in_steps(weights) }
            })
            .collect()
    }
}

/// The weights in whole steps that make one; the smallest left out.
fn in_steps(mut weights: Vec<(usize, f32)>) -> Vec<(usize, f32)> {
    weights.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let most = weights[0];
    weights.retain(|w| w.1 >= LEAST_WEIGHT);
    weights.truncate(4);
    if weights.is_empty() {
        weights.push(most);
    }
    let total: f32 = weights.iter().map(|w| w.1).sum();
    let mut steps: Vec<(usize, i32)> = weights.iter().map(|w| (w.0, (w.1 / total * WEIGHT_STEPS).round() as i32)).collect();
    let over = steps.iter().map(|s| s.1).sum::<i32>() - WEIGHT_STEPS as i32;
    steps[0].1 -= over;
    steps.retain(|s| s.1 > 0);
    steps.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    steps.into_iter().map(|(b, s)| (b, s as f32 / WEIGHT_STEPS)).collect()
}
