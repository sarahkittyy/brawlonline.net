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
#[derive(Clone)]
pub struct Hung {
    pub place: Vec3,
    pub normal: Vec3,
    /// Bones and how much of each: most first, one in all.
    pub weights: Vec<(usize, f32)>,
}

/// Along which the body's parts lie: each limb from its bone to the next one's.
const LIMBS: [(&str, &str); 28] = [
    ("HipN", "WaistN"), ("WaistN", "BustN"), ("BustN", "NeckN"), ("NeckN", "HeadN"), ("LShoulderJ", "LArmJ"), ("LArmJ", "LHandN"),
    ("RShoulderJ", "RArmJ"), ("RArmJ", "RHandN"), ("LLegJ", "LKneeJ"), ("LKneeJ", "LFootJ"), ("RLegJ", "RKneeJ"), ("RKneeJ", "RFootJ"),
    ("LFootJ", "LToeN"), ("RFootJ", "RToeN"), ("LHandN", "L2ndNa"), ("LHandN", "L3rdNa"), ("RHandN", "R2ndNa"), ("RHandN", "R3rdNa"),
    ("L1stNa", "L1stNb"), ("L2ndNa", "L2ndNb"), ("L3rdNa", "L3rdNb"), ("L4thNa", "L4thNb"), ("LThumbNa", "LThumbNb"),
    ("R1stNa", "R1stNb"), ("R2ndNa", "R2ndNb"), ("R3rdNa", "R3rdNb"), ("R4thNa", "R4thNb"), ("RThumbNa", "RThumbNb"),
];
/// Parts of a hand: one that leads nowhere is turned as the one it is on.
const OF_HAND: [&str; 5] = ["1stN", "2ndN", "3rdN", "4thN", "ThumbN"];
/// Parts that move the whole fighter or hold another: no mesh stands by them.
const NOT_BODY: [&str; 2] = ["ThrowN", "TransN2"];
/// Pivots of the whole body. Their places differ between the games, and Brawl moves the hips below them instead.
const PIVOTS: [&str; 2] = ["XRotN", "YRotN"];
/// What stands on the ground, and so keeps its height over it: Brawl has some ankles higher up the leg.
const ON_GROUND: [&str; 4] = ["LFootJ", "RFootJ", "LToeN", "RToeN"];
/// Parts of the trunk that Brawl may have elsewhere in the same body.
const TRUNK: [&str; 4] = ["WaistN", "WaistNb", "BustN", "BodyN"];
/// How far from where the body around it says, of his height, before such a part goes by the body.
const ASTRAY: f32 = 0.06;
/// How much (the cosine) a tail or a cape may lie another way than Brawl's and still keep its own shape: over it, it is laid
/// along Brawl's, as its swinging starts from there.
const SAME_WAY: f32 = 0.93;
/// Bones of the spine Melee's skeleton may lack: the one below, it, and what it carries.
const SPINE: [(&str, &str, [&str; 2]); 2] = [("HipN", "WaistN", ["BustN", "NeckN"]), ("WaistN", "BustN", ["NeckN", "HeadN"])];
/// The smallest share of a point a bone keeps.
const LEAST_WEIGHT: f32 = 0.03;
/// Weights go in steps of this: each other mix is one more matrix in the game's memory.
const WEIGHT_STEPS: f32 = 20.0;

pub struct Hanger {
    /// For each joint: its bone, and how a place in Melee's body becomes one in Brawl's.
    moves: Vec<(usize, Mat)>,
    turns: Vec<(usize, f32)>,
    bends: Vec<Bend>,
    pub named: usize,
}

/// Where Brawl's spine bends and Melee's doesn't: what hangs from `below` follows `bone` from there on, or the chest would
/// stay behind when the shoulders and the head lean.
struct Bend {
    below: usize,
    bone: usize,
    at: Vec3,
    up: Vec3,
    /// Over how much of the way it goes from the one to the other.
    over: f32,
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

/// Where each named joint goes: its bone's place, but for the few where Brawl's bone is elsewhere in the same body. The mesh
/// around such a joint keeps its place in the body, and moves with the bone all the same.
fn targets(joints: &[Joint], bones: &[Bone], names: &[Option<(&str, usize)>], joint_of: &HashMap<&str, usize>, bone_of: &HashMap<&str, usize>, size: f32, astray: f32) -> Vec<Vec3> {
    // How far a bone is from where the body's size alone says.
    let off = |name: &str| -> Option<Vec3> {
        let (at, m) = (bones[*bone_of.get(name)?].bind.at(), joints[*joint_of.get(name)?].world.at());
        Some(std::array::from_fn(|k| at[k] - size * m[k]))
    };
    let named_above = |j: usize| std::iter::successors(joints[j].parent, |&p| joints[p].parent).find_map(|p| names[p].map(|n| n.0));
    joints
        .iter()
        .enumerate()
        .map(|(j, joint)| {
            let m = joint.world.at();
            let by = |off: Vec3| std::array::from_fn(|k| size * m[k] + off[k]);
            let Some((name, bone)) = names[j] else { return by([0.0; 3]) };
            let at = bones[bone].bind.at();
            if PIVOTS.contains(&name) {
                return off("HipN").map_or(at, by);
            }
            if ON_GROUND.contains(&name) {
                return [at[0], size * m[1], at[2]];
            }
            if TRUNK.contains(&name) {
                let below = (0..joints.len()).filter(|&c| named_above(c) == Some(name)).filter_map(|c| names[c].map(|n| n.0));
                let around: Vec<Vec3> = named_above(j).filter(|n| !PIVOTS.contains(n)).into_iter().chain(below).filter(|n| *n != name).filter_map(off).collect();
                if !around.is_empty() {
                    let mean: Vec3 = std::array::from_fn(|k| around.iter().map(|o| o[k]).sum::<f32>() / around.len() as f32);
                    if length(minus(off(name).unwrap_or(mean), mean)) > astray {
                        return by(mean);
                    }
                }
            }
            at
        })
        .collect()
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
        // What swings has names of its own, which say nothing of the body's size.
        for &(j, name) in fighter.swings.iter().flatten().filter(|s| s.0 < joints.len()) {
            if let Some((name, bone)) = bone_of.get_key_value(name) {
                names[j] = Some((name, *bone));
            }
        }
        let tall = |ys: &mut dyn Iterator<Item = f32>| ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        let (low, high) = tall(&mut joint_of.values().map(|&j| joints[j].world.at()[1]));
        let (bone_low, bone_high) = tall(&mut joint_of.keys().map(|n| bones[bone_of[n]].bind.at()[1]));
        if named < 6 || high - low < 0.5 {
            return Err("The Melee costume's skeleton isn't its fighter's.".into());
        }
        let size = ((bone_high - bone_low) / (high - low)).clamp(0.3, 3.0);
        let mut targets = targets(joints, bones, &names, &joint_of, &bone_of, size, (bone_high - bone_low) * ASTRAY);
        // What swings keeps its shape and place on the body, and only follows its own bones; or is laid along Brawl's.
        let mut laid: HashMap<usize, Option<usize>> = HashMap::new();
        let mut kept: Vec<usize> = Vec::new();
        for swing in &fighter.swings {
            let swing: Vec<usize> = swing.iter().map(|s| s.0).filter(|&j| j < joints.len() && names[j].is_some()).collect();
            let [first, .., last] = swing[..] else {
                kept.extend(swing);
                continue;
            };
            let brawls = |j: usize| names[j].map_or([0.0; 3], |n| bones[n.1].bind.at());
            let (own, other) = (minus(joints[last].world.at(), joints[first].world.at()), minus(brawls(last), brawls(first)));
            let longer = length(other) / (size * length(own)).max(0.01);
            if dot(unit(own), unit(other)) > SAME_WAY && (0.7..1.4).contains(&longer) {
                kept.extend(swing);
                continue;
            }
            swing.iter().for_each(|&j| targets[j] = brawls(j));
            laid.extend(swing.iter().enumerate().map(|(i, &j)| (j, swing.get(i + 1).copied())));
        }
        let mut moves: Vec<(usize, Mat)> = Vec::with_capacity(joints.len());
        let mut turned: Vec<Option<[Vec3; 3]>> = vec![None; joints.len()];
        for (j, joint) in joints.iter().enumerate() {
            let Some((name, mut bone)) = names[j] else {
                let root = [[size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size]];
                moves.push(joint.parent.map_or((0, Mat::about(root, [0.0; 3], [0.0; 3])), |p| moves[p]));
                continue;
            };
            if let Some(parent) = joint.parent.filter(|_| kept.contains(&j)) {
                moves.push((bone, moves[parent].1));
                turned[j] = turned[parent];
                continue;
            }
            let (from, to) = (joint.world.at(), targets[j]);
            if let Some(&hips) = bone_of.get("HipN").filter(|_| PIVOTS.contains(&name) && joint_of.contains_key("HipN")) {
                bone = hips;
            }
            let mut turn = [[size, 0.0, 0.0], [0.0, size, 0.0], [0.0, 0.0, size]];
            let of_hand = OF_HAND.iter().any(|p| name.contains(p));
            let next = match laid.get(&j) {
                Some(next) => *next,
                None => LIMBS.iter().filter(|(a, _)| *a == name).find_map(|(_, b)| joint_of.get(b).copied()),
            };
            if let Some(next_joint) = next {
                let (u, v) = (minus(joints[next_joint].world.at(), from), minus(targets[next_joint], to));
                let least = if of_hand { 0.1 } else { 0.3 };
                if length(u) > if of_hand { least } else { 0.5 * size.min(1.0) } && length(v) > least {
                    let along = (length(v) / length(u)).clamp(0.6 * size, 1.6 * size);
                    let (u, v) = (unit(u), unit(v));
                    // Longer along the limb alone, then turned.
                    let stretch: [Vec3; 3] = std::array::from_fn(|r| std::array::from_fn(|c| size * f32::from(u8::from(r == c)) + (along - size) * u[r] * u[c]));
                    let t = turn_between(u, v);
                    turn = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| t[r][k] * stretch[k][c]).sum()));
                    turned[j] = Some(t);
                }
            }
            if (of_hand || laid.contains_key(&j)) && turned[j].is_none() {
                turned[j] = std::iter::successors(joint.parent, |&p| joints[p].parent).find_map(|p| turned[p]);
                turn = turned[j].map_or(turn, |t| t.map(|r| r.map(|v| v * size)));
            }
            moves.push((bone, Mat::about(turn, from, to)));
        }
        let bends = SPINE.iter().filter_map(|(below, name, above)| {
            if joint_of.contains_key(name) || !joint_of.contains_key(below) {
                return None;
            }
            let (below, bone) = (*bone_of.get(below)?, *bone_of.get(name)?);
            let above = above.iter().filter(|a| joint_of.contains_key(*a)).find_map(|a| bone_of.get(a))?;
            let (at, from, to) = (bones[bone].bind.at(), bones[below].bind.at(), bones[*above].bind.at());
            let over = length(minus(at, from)).min(length(minus(to, at)));
            (over > 0.1).then(|| Bend { below, bone, at, up: unit(minus(to, from)), over })
        });
        let bends = bends.collect();
        Ok(Hanger { moves, named, turns: fighter.turns.clone(), bends })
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
                    let mut add = |bone: usize, weight: f32| match weights.iter_mut().find(|w| w.0 == bone) {
                        Some(w) => w.1 += weight,
                        None => weights.push((bone, weight)),
                    };
                    let bone = self.moves[joint].0;
                    let bend = self.bends.iter().find(|b| b.below == bone);
                    let past = bend.map_or(0.0, |b| (dot(minus(at, b.at), b.up) / b.over + 0.5).clamp(0.0, 1.0));
                    if let Some(bend) = bend.filter(|_| past > 0.0) {
                        add(bend.bone, weight * past);
                    }
                    if past < 1.0 {
                        add(bone, weight * (1.0 - past));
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
