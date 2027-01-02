//! What a fighter holds or throws. Melee has it in the fighter's own file (`PlGw.dat`), which a skin may bring along:
//! Greg Heffley's diary and cheese, a banana's splits. Project+ has Mr. Game & Watch's, Fox's and Falco's blasters and
//! Ness's bat in the costume's file instead, so a skin of ours can have its own. They are looks there as the body is:
//! what they hit and how they fly is in files no costume has. Here too Project+'s bones stay and only the mesh is new.

use super::dat::{Body, Dat, FlatColours, Part, Prop};
use super::fighters::{As, MeleeFighter, Piece, PropOf};
use super::hang::Hung;
use super::maths::Mat;
use super::model::{Mesh, Stock};
use super::{bad, folders, material, turns, Colours, Converted, Entry, Painter, DEPTH_ALONE, MODELS, STEEL_COPY};
use crate::brres_edit::{of_subs, read_group, NewSub};

/// Where an entry of a costume says what it belongs to: 0 the body, and each thing its own.
const GROUP: usize = 8;

/// The textures of the new costume.
#[derive(Default)]
pub(super) struct Files {
    pub of_body: Vec<NewSub>,
    /// Project+'s own costume has textures for the body. Then its things use those (Fox's blaster).
    pub has_bodys: bool,
    /// Else a thing finds only those of its own group.
    pub of_groups: Vec<(u8, Vec<NewSub>)>,
}

impl Files {
    pub fn count(&self) -> usize {
        self.of_body.len() + self.of_groups.iter().map(|g| g.1.len()).sum::<usize>()
    }
    /// The textures of each thing, before its model as Project+ has them.
    pub fn insert(self, entries: &mut Vec<Entry>) {
        for (group, files) in self.of_groups {
            let Some(at) = entries.iter().position(|e| e.header[GROUP] == group) else { continue };
            let mut header = entries[at].header;
            header[..4].copy_from_slice(&[0, 3, 0, 0]);
            entries.insert(at, Entry { header, data: of_subs(&files) });
        }
    }
}

/// What of the fighter's own file a skin has changed.
#[derive(Default)]
pub(super) struct Things<'a> {
    file: Option<&'a Dat<'a>>,
    pub changed: Vec<(&'a PropOf, Prop)>,
    pub colours: Option<FlatColours>,
    pub notes: Vec<String>,
}

impl<'a> Things<'a> {
    pub fn read(fighter: &'a MeleeFighter, file: Option<&'a Dat<'a>>) -> Result<Things<'a>, String> {
        let Some(dat) = file else { return Ok(Things::default()) };
        let mut out = Things { file, colours: dat.flat_colours()?, ..Things::default() };
        for prop in &fighter.props {
            // (One that can't be read stays Project+'s: the costume is still the skin.)
            match dat.prop(prop.number) {
                Ok(Some(own)) if own.print != prop.print => out.changed.push((prop, own)),
                Ok(_) => {}
                Err(e) => out.notes.push(format!("prop {} stays Project+'s: {e}", prop.number)),
            }
        }
        Ok(out)
    }
}

/// The places of a part's points on `to`, a bone that stands at `bind`.
fn placed(body: &Body, part: &Part, joint: usize, piece: &Piece, to: usize, bind: &Mat) -> Option<Vec<Hung>> {
    let own = Mat::rows(piece.to);
    let from = if piece.stands { own } else { own.times(&body.joints[joint].world.inverse()?) };
    let whole = bind.times(&from);
    let points = part.points.iter().map(|p| {
        let total: f32 = p.hangs.iter().map(|h| h.1).sum();
        let total = if total.abs() > 1e-6 { total } else { 1.0 };
        let (mut place, mut normal) = ([0.0; 3], [0.0; 3]);
        for &(joint, weight) in &p.hangs {
            let j = &body.joints[joint];
            let path = if p.blended { j.world.times(&j.unbind) } else { j.world };
            let (at, facing) = (path.point(p.place), path.normal(p.normal));
            for k in 0..3 {
                place[k] += weight / total * at[k];
                normal[k] += weight / total * facing[k];
            }
        }
        Hung { place: whole.point(place), normal: whole.normal(normal), weights: vec![(to, 1.0)] }
    });
    Some(points.collect())
}

/// A prop's pieces on the bones of Project+'s model. `all_on`: every one of them on this bone.
#[expect(clippy::too_many_arguments, reason = "what one prop is made of")]
pub(super) fn pieces(painter: &mut Painter, things: &Things, prop: &PropOf, of: &Prop, all_on: Option<&str>, kept: &Stock, colours: &Colours, out: &mut Converted) -> Vec<Mesh> {
    let Some(dat) = things.file else { return Vec::new() };
    let parts: Vec<&Part> = of.body.parts.iter().filter(|p| !material::is_clear(p)).collect();
    let taken = painter.take(dat, parts.iter().copied(), &mut out.notes);
    let mut meshes = Vec::new();
    for part in parts {
        let Some(&(mut joint, _)) = part.points.first().and_then(|p| p.hangs.first()) else { continue };
        // (What hangs from a joint of the author's own goes with the one above it.)
        let piece = loop {
            if let Some(piece) = prop.pieces.iter().find(|p| p.joints.is_none_or(|j| j.contains(&joint))) {
                break Some(piece);
            }
            let Some(above) = of.body.joints[joint].parent else { break None };
            joint = above;
        };
        let Some(piece) = piece else { continue };
        let kind = match (&of.lists, piece.joints) {
            (_, None) => As::Itself,
            (Some([figure, _]), _) if figure.contains(&joint) => As::Figure,
            (Some([_, line]), _) if line.contains(&joint) => As::Line,
            (_, Some([figure, _])) => if joint == figure { As::Figure } else { As::Line },
        };
        let name = all_on.unwrap_or(piece.bone);
        let Some(bone) = kept.bones.iter().position(|b| b.name == name) else { continue };
        // (Some authors draw a whole thing as the figure, its own line under it, by the order of its parts alone.)
        let by_order = kind == As::Figure && part.material.mode & material::OVER_ALL != 0;
        for &turn in if by_order { &[2, DEPTH_ALONE] } else { turns(kind) } {
            let Some(points) = placed(&of.body, part, joint, piece, bone, &kept.bones[bone].bind) else { continue };
            let mut material = part.material.clone();
            let cull = if kind == As::Itself { part.cull } else { 0 };
            if kind != As::Itself {
                colours.on(&mut material, kind, turn);
            }
            if by_order && turn != DEPTH_ALONE {
                material.mode = material.mode & !material::OVER_ALL | material::NO_DEPTH;
            }
            meshes.push(painter.mesh(&taken, &material, part, cull, points, bone, turn));
        }
    }
    meshes.sort_by_key(|m| m.turn);
    meshes
}

/// The changed props in place of Project+'s, each in the entry of its model.
#[expect(clippy::too_many_arguments, reason = "the parts of a costume that change")]
pub(super) fn put(things: &Things, entries: &mut [Entry], short: &str, side: u32, colours: &Colours, files: &mut Files, replaced: &mut Vec<usize>, out: &mut Converted) -> Result<(), String> {
    for (prop, of) in things.changed.iter().filter(|(p, _)| p.model != "-") {
        for (model, bone) in std::iter::once((prop.model, None)).chain(prop.also.iter().map(|(model, bone)| (*model, Some(*bone)))) {
            let found = entries.iter().enumerate().find_map(|(i, e)| {
                let models = folders(&e.data).ok()?.into_iter().find(|f| f.0 == MODELS)?.1;
                let [(name, at)] = &models[..] else { return None };
                (name == model.as_bytes()).then(|| (i, name.clone(), *at))
            });
            let Some((i, name, at)) = found else {
                out.notes.push(format!("this costume has no {model}"));
                continue;
            };
            let kept = Stock::read(&entries[i].data, at, name)?;
            let steel = has_steel(&entries[i].data, at)?;
            let mut painter = Painter::new(short, files.count(), side);
            let meshes = pieces(&mut painter, things, prop, of, bone, &kept, colours, out);
            // (One a modder hides is hidden.)
            let (brres, textures) = painter.model(&kept, meshes, steel, &mut out.triangles)?;
            entries[i].data = brres;
            if files.has_bodys {
                files.of_body.extend(textures);
            } else if !textures.is_empty() {
                let group = entries[i].header[GROUP];
                match files.of_groups.iter_mut().find(|g| g.0 == group) {
                    Some(g) => g.1.extend(textures),
                    None => files.of_groups.push((group, textures)),
                }
            }
            replaced.push(i);
        }
    }
    Ok(())
}

/// Whether the model has materials for the Metal Box.
fn has_steel(brres: &[u8], model: usize) -> Result<bool, String> {
    let at = word(brres, model + 0x10 + 4 * 6).ok_or_else(bad)? as usize;
    Ok(at != 0 && read_group(brres, model + at)?.iter().any(|m| m.0.ends_with(STEEL_COPY.as_bytes())))
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Project+ colours what it has of Mr. Game & Watch's by an animation (`AnmClr`), a picture for each of his costumes: all
/// get this one's, so that what the skin doesn't bring goes with what it does.
pub(super) fn paint(entries: &mut [Entry], colours: &Colours) {
    if colours.unknown {
        return;
    }
    for e in entries {
        let Ok(all) = folders(&e.data) else { continue };
        for (_, at) in all.into_iter().filter(|f| f.0 == b"AnmClr(NW4R)").flat_map(|f| f.1) {
            let _ = repaint(&mut e.data, at, colours);
        }
    }
}

fn repaint(b: &mut [u8], at: usize, colours: &Colours) -> Option<()> {
    let materials = read_group(b, at + word(b, at + 0x10)? as usize).ok()?;
    let frames = b.get(at + 0x1C..at + 0x1E).map(|v| usize::from(u16::from_be_bytes([v[0], v[1]])))?;
    for (name, material) in materials {
        let colour = if name.starts_with(b"AGame") {
            colours.figure
        } else if name.starts_with(b"Brd") {
            colours.line
        } else {
            continue;
        };
        // (Its flags say that each picture has a colour of its own.)
        if word(b, material + 4)? & 3 != 0 {
            continue;
        }
        let list = material + 0xC + word(b, material + 0xC)? as usize;
        for c in b.get_mut(list..list + 4 * frames)?.chunks_exact_mut(4) {
            c[..3].copy_from_slice(&colour[..3]);
        }
    }
    Some(())
}
