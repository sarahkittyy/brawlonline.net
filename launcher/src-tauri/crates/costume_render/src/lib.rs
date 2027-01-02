//! Draws the pictures the game shows a costume with (its portrait on the character select screen, its battle portrait
//! and its stock icon) from the costume's own file, without the game: posed, lit and framed as Project+'s are.
//!
//! A port of crephobia's costume-renderer (<https://github.com/crephobia/costume-renderer> at f64ee32, MIT: LICENSE),
//! whose poses, cameras and lights are CSProject's (CREDITS.md). A port and not the C itself, because the files are
//! strangers': here one that is wrong ends in a picture that looks wrong, or none.
//!
//! What differs from it:
//! - a part may have any number of points to one primitive (it reads 4096: a head of 4,000 triangles had holes);
//! - a bone is where its own numbers put it, as in the game, and not where its matrix does (a head hung in the air);
//! - no `prop` meshes (pose.rs);
//! - one size, twice the game's; a costume with no head of its own has an icon of all of it.

mod bytes;
mod clear;
mod combiner;
mod costume;
mod draw;
mod material;
mod mesh;
mod model;
mod motion;
pub mod parts;
mod picture;
mod pose;
mod scene;
mod shade;
mod shadow;
mod simd;
mod stage;
mod tables;
#[cfg(test)]
mod tests;
mod texture;
mod vec3;

pub use costume::own_name;
pub use motion::bones_at_start;
use costume::Costume;
use draw::{draw, Box};
use material::Projection;
use mesh::Mesh;
use picture::{add_outline, bounds, crop, cut_out, fit_body, fit_crop, fit_icon, is_in_place};
use pose::Pose;
use shade::View;
use simd::max;
pub use stage::{draw_stage, Floor, Ground};

/// The pictures' sizes: twice the game's.
pub const CSP: (u32, u32) = (256, 320);
pub const BP: (u32, u32) = (192, 224);
pub const STC: (u32, u32) = (64, 64);

/// A larger drawing is of a model whose size makes no sense.
const MAX_SIDE: f32 = 4000.0;
const MAX_AREA: f32 = 6_000_000.0;
/// The shadow maps' sides, for the fighter and for its head alone.
const SHADOWS: usize = 450;
const HEAD_SHADOWS: usize = 220;

/// Eight bits a channel, the colours not multiplied by the alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Pictures {
    pub csp: Rgba,
    pub bp: Rgba,
    pub stc: Rgba,
}

/// Reflections are looked up around the camera, or halfway to a light above it.
fn aim_reflections(mesh: &mut Mesh, view: &View) {
    let light = (view.right + view.up + view.back).unit();
    let half = (light + view.back).unit();
    for layer in mesh.materials.iter_mut().flat_map(|m| &mut m.layers) {
        let z = if layer.projection == Projection::Camera || !layer.of_light { view.back } else { half };
        layer.axis_x = view.up.cross(z).unit();
        layer.axis_y = z.cross(layer.axis_x);
    }
}

fn part_size(part: Box, zoom: f32) -> Result<(), &'static str> {
    let (width, height) = (part.width as f32 * zoom, part.height as f32 * zoom);
    let near = |n: i32| (-100_000..100_000).contains(&n);
    let sane = near(part.x) && near(part.y) && part.width > 0 && part.height > 0 && width.max(height) < MAX_SIDE && width * height < MAX_AREA;
    if sane { Ok(()) } else { Err("its size makes no sense") }
}

/// The two first digits next to each other in a file's name: the costume's number.
fn costume_number(name: &str) -> i64 {
    let two = name.as_bytes().windows(2).find(|w| w.iter().all(u8::is_ascii_digit));
    two.map_or(0, |w| i64::from(w[0] - b'0') * 10 + i64::from(w[1] - b'0'))
}

/// Whether the fighter whose files are `Fit<fighter>` can be drawn.
pub fn has_pose(fighter: &str) -> bool {
    Pose::of(fighter).is_some()
}

/// The pictures of costume file `pac`, one of the fighter whose files are `Fit<fighter>`.
pub fn render(pac: &[u8], fighter: &str) -> Result<Pictures, &'static str> {
    let mut pose = Pose::of(fighter).ok_or("no pose for this fighter")?;
    let resources = costume::resources(pac);
    let mut costume = Costume::read(&resources);
    if let Some((other, _)) = pose.others.iter().find(|(_, material)| costume.has_material(material)).cloned() {
        pose.read(&other);
    }

    let number = costume_number(&own_name(pac));
    let mut mesh = Mesh::default();
    let mut used = Vec::new();
    for (i, actor) in pose.actors.iter().enumerate() {
        match costume.find_model(actor).filter(|m| !used.contains(m)) {
            Some(model) => {
                mesh.add_model(&mut costume, model, actor, number);
                used.push(model);
            }
            None if i == 0 => return Err("no model in it"),
            None => {}
        }
    }
    if mesh.all.corners.is_empty() {
        return Err("nothing to draw in it");
    }
    mesh.close_seams();
    let has_head = !mesh.head.corners.is_empty();
    if !has_head {
        mesh.all_is_head();
    }
    let (body, head) = (bounds(&mesh, &pose, false), bounds(&mesh, &pose, true));
    let view = View::of(&pose);
    aim_reflections(&mut mesh, &view);
    combiner::measure_reflections(&mut mesh, view.back);
    combiner::find_see_through(&mut mesh);

    let in_place = has_head && is_in_place(&pose.usual_head, head);
    let csp = if in_place { crop(&pose.csp) } else { fit_body(&pose.csp, &pose.usual_body, body) };
    let bp = if in_place { crop(&pose.bp) } else { fit_crop(&pose.bp, &pose.usual_head, head) };
    let stc = fit_icon(&pose.stc, &pose.usual_head, head);
    // The two big pictures are cut from one drawing.
    part_size(csp, 1.0).and(part_size(bp, 1.0))?;
    let (x, y) = (csp.x.min(bp.x), csp.y.min(bp.y));
    let both = Box { x, y, width: (csp.x + csp.width).max(bp.x + bp.width) - x, height: (csp.y + csp.height).max(bp.y + bp.height) - y };
    let zoom = max(576.0 / csp.width as f32, 354.24 / bp.width as f32).min(3.0);
    part_size(both, zoom)?;
    let big = draw(&mesh, &pose, false, both, zoom, SHADOWS);
    let cut = |part: Box, (w, h): (u32, u32)| cut_out(&big, part, both, zoom, w as usize, h as usize);
    let (csp, bp) = (cut(csp, CSP), cut(bp, BP));

    let zoom = (224.0 / stc.width as f32).min(3.0);
    part_size(stc, zoom)?;
    mesh.close_loose_ends();
    let icon = draw(&mesh, &pose, true, stc, zoom, HEAD_SHADOWS);
    let mut stc = cut_out(&icon, stc, stc, zoom, STC.0 as usize, STC.1 as usize);
    add_outline(&mut stc);
    Ok(Pictures { csp, bp, stc })
}
