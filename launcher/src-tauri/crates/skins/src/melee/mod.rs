//! Melee costumes (`Pl<Fighter><Colour>.dat`, as SSBM Nucleus has them) made into Project+ ones.
//!
//! The new costume is Project+'s own file of the same fighter with another mesh, other materials and other textures. Its
//! skeleton stays as it is, byte for byte, which is what makes a skin safe online; animations aren't part of a costume in
//! either game. Textures are copied as they are: both consoles' graphics chips read the same formats.

mod dat;
mod find;
pub mod fighters;
mod hang;
mod material;
mod maths;
mod model;
#[cfg(test)]
mod tests;

use crate::brres_edit::{apart, of_subs, read_group, NewSub};
use costume_render::parts::StillPart;
use dat::{Dat, Layer, Material, Part};
use fighters::{As, MeleeFighter};
pub use find::{costumes, is_costume, who, Costume, MAX_FILE};
use model::{Mesh, Stock, Texture};
use crate::extra_slots::Image;
use crate::texture_encode::{encode, scaled};
use ppo_brawl_assets::formats::brres::{build_plt0, build_tex0, decode_tex0, parse_plt0, parse_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use std::collections::HashMap;

/// Counted up when the same file becomes another costume than before: those kept are made again.
pub const VERSION: u32 = 1;
/// The turn of a part that is there for its depth alone.
const DEPTH_ALONE: u8 = 10;
/// The bones that show what is the game's own: Fox's and Falco's blasters, Ness's bat.
const STAYS: [&str; 2] = ["BlasterM", "NormalBatM"];
/// The Metal Box's texture, which is the game's own.
const STEEL: &str = "metal00";
const MODELS: &[u8] = b"3DModels(NW4R)";
const TEXTURES: &[u8] = b"Textures(NW4R)";

pub struct Converted {
    /// The costume: an ARC, not packed.
    pub arc: Vec<u8>,
    pub triangles: usize,
    pub bones_matched: usize,
    pub notes: Vec<String>,
}

struct Entry {
    header: [u8; 0x20],
    data: Vec<u8>,
}

fn bad() -> String {
    "Project+'s costume can't be read.".into()
}

fn entries(arc: &[u8]) -> Result<Vec<Entry>, String> {
    let count = arc.get(6..8).map(|b| u16::from_be_bytes([b[0], b[1]])).ok_or_else(bad)?;
    let mut at = 0x40;
    (0..count)
        .map(|_| {
            let header: [u8; 0x20] = arc.get(at..at + 0x20).and_then(|h| h.try_into().ok()).ok_or_else(bad)?;
            let size = u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize;
            let data = arc.get(at + 0x20..at + 0x20 + size).ok_or_else(bad)?.to_vec();
            at = (at + 0x20 + size).next_multiple_of(0x20);
            Ok(Entry { header, data })
        })
        .collect()
}

/// The folders of a BRRES: each name and its files.
fn folders(brres: &[u8]) -> Result<Vec<(Vec<u8>, Vec<(Vec<u8>, usize)>)>, String> {
    if !brres.starts_with(b"bres") {
        return Ok(Vec::new());
    }
    let root = brres.get(12..14).map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])) + 8).ok_or_else(bad)?;
    read_group(brres, root)?.into_iter().map(|(name, at)| Ok((name, read_group(brres, at)?))).collect()
}

/// The point's coordinates on a texture, with the layer's own placing already in them.
fn placed(l: &Layer, uv: [f32; 2]) -> [f32; 2] {
    let part = |k: usize| if l.scale[k].abs() < 1e-5 { 0.0 } else { l.repeat[k] / l.scale[k] };
    let (x, y) = (uv[0] - l.shift[0], uv[1] - l.shift[1]);
    let (sin, cos) = l.turn.sin_cos();
    [(cos * x + sin * y) * part(0), (cos * y - sin * x) * part(1)]
}

/// A Melee costume file, of which fighter, and which colour its name says.
pub struct Source<'a> {
    pub file: &'a [u8],
    pub fighter: &'a MeleeFighter,
    pub colour: &'a str,
}

/// What the new costume has in it so far.
#[derive(Default)]
struct Textures {
    of_model: Vec<Texture>,
    files: Vec<NewSub>,
}

/// `convert`, with the textures as small as `fits` asks for: whole first, then no side longer than 512, 256 and 128.
pub fn convert_to_fit(sources: &[Source], stock: &[u8], fits: impl Fn(&[u8]) -> bool) -> Result<Converted, String> {
    let mut made = convert(sources, stock, u32::MAX)?;
    for side in [512, 256, 128] {
        if fits(&made.arc) {
            break;
        }
        made = convert(sources, stock, side)?;
        made.notes.push(format!("textures made smaller, {side} at most"));
    }
    Ok(made)
}

/// Melee costumes as one of Project+'s, made on `stock`, the unpacked file of a costume of the fighter. One source, or for
/// the Ice Climbers one each: a climber without one stays as Project+ has them. `side`: the
/// longest a texture's side may be.
pub fn convert(sources: &[Source], stock: &[u8], side: u32) -> Result<Converted, String> {
    let mut entries = entries(stock)?;
    let mut out = Converted { arc: Vec::new(), triangles: 0, bones_matched: 0, notes: Vec::new() };
    let mut files: Vec<NewSub> = Vec::new();
    let mut replaced = Vec::new();
    let of_textures = |e: &Entry| folders(&e.data).is_ok_and(|f| f.iter().any(|f| f.0 == TEXTURES) && f.iter().all(|f| f.0 != MODELS));
    let old = match entries.iter().find(|e| of_textures(e)) {
        Some(e) => apart(&e.data).ok_or_else(bad)?,
        None => Vec::new(),
    };
    let mut others: Vec<Vec<u8>> = Vec::new();
    for source in sources {
        // (The bodies come first, before shadows and what a fighter throws.)
        let body = if source.fighter.code == "Nn" { 1 } else { 0 };
        let models = entries.iter().enumerate().filter_map(|(i, e)| Some((i, folders(&e.data).ok()?.iter().find(|f| f.0 == MODELS)?.1.first()?.clone())));
        let (at, (name, model)) = models.clone().nth(body).ok_or_else(bad)?;
        let kept = Stock::read(&entries[at].data, model, name)?;
        // What Melee has in files of its own, and Project+ in the costume's.
        let own: Vec<_> = STAYS.iter().flat_map(|bone| costume_render::parts::shown_by(&entries[at].data, model, bone)).collect();
        let homes = source.fighter.shown.iter().filter_map(|(bone, ..)| Some((*bone, Home::of(&costume_render::parts::shown_by(&entries[at].data, model, bone))?))).collect();
        others.extend(own.iter().map(|p| p.texture.clone().into_bytes()));
        let has_palette = |name: &str| old.iter().any(|t| t.0 == name.as_bytes() && t.2.is_some());
        let (brres, textures) = body_of(source, &kept, (&own, &has_palette, &homes), files.len(), side, &mut out)?;
        entries[at].data = brres;
        files.extend(textures);
        replaced.push(at);
    }

    // The textures of the bodies they were of are left out; what other models of the costume use stays.
    others.extend(entries.iter().enumerate().filter(|(i, _)| !replaced.contains(i)).flat_map(|(_, e)| used_textures(&e.data).unwrap_or_default()));
    match entries.iter().position(of_textures) {
        Some(place) => {
            files.extend(old.into_iter().filter(|t| others.contains(&t.0)));
            entries[place].data = of_subs(&files);
        }
        // (Mr. Game & Watch has none.)
        None => {
            let place = replaced[0] + 1;
            let mut header = entries[replaced[0]].header;
            header[..2].copy_from_slice(&3u16.to_be_bytes());
            entries.insert(place, Entry { header, data: of_subs(&files) });
        }
    }

    out.arc = stock[..0x40].to_vec();
    out.arc[6..8].copy_from_slice(&(entries.len() as u16).to_be_bytes());
    for e in &entries {
        let mut header = e.header;
        header[4..8].copy_from_slice(&(e.data.len() as u32).to_be_bytes());
        out.arc.extend_from_slice(&header);
        out.arc.extend_from_slice(&e.data);
        out.arc.resize(out.arc.len().next_multiple_of(0x20), 0);
    }
    Ok(out)
}

/// The names of the textures a BRRES's models use.
fn used_textures(brres: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    for (_, at) in folders(brres)?.into_iter().filter(|f| f.0 == MODELS).flat_map(|f| f.1) {
        let links = brres.get(at + 0x10 + 4 * 9..at + 0x10 + 4 * 10).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad)? as usize;
        if links != 0 {
            out.extend(read_group(brres, at + links)?.into_iter().map(|t| t.0));
        }
    }
    Ok(out)
}

/// A texture halved until no side is longer than `most`; `None` for one that is small enough.
fn smaller(tex: &[u8], palette: Option<&[u8]>, most: u32) -> Option<Vec<u8>> {
    let info = parse_tex0(tex, "").ok()?;
    let (mut w, mut h) = (info.width, info.height);
    while w.max(h) > most && w.min(h) > 8 {
        (w, h) = (w / 2, h / 2);
    }
    if w == info.width {
        return None;
    }
    let palette = palette.and_then(|p| parse_plt0(p, "").ok());
    let image = decode_tex0(&info, palette.as_ref()).ok()?;
    let clear = image.rgba.chunks_exact(4).any(|p| !matches!(p[3], 0 | 255));
    // (One with a palette has as many colours again once it is mixed.)
    let format = if !info.has_palette { info.format } else if clear { gx_format::RGB5A3 } else { gx_format::CMPR };
    let image = scaled(&Image { width: image.width, height: image.height, rgba: image.rgba }, w, h);
    Some(build_tex0(format, w as u16, h as u16, &encode(format, &image)?))
}

/// Melee's colour for a plain Mr. Game & Watch, which is in the game and not in the costume.
fn flat_colour(costume: &str) -> [u8; 4] {
    match costume {
        "Re" => [0x6E, 0, 0, 255],
        "Bu" => [0, 0, 0x6E, 255],
        "Gr" => [0, 0x6E, 0, 255],
        _ => [0, 0, 0, 255],
    }
}

/// One body: its BRRES and its textures, which are numbered from `first`.
/// What of Project+'s model the new one goes by: the parts that stay, which textures have a palette, and the places of those
/// Melee's are put in.
type Own<'a> = (&'a [StillPart], &'a dyn Fn(&str) -> bool, &'a HashMap<&'static str, Home>);

/// Where Project+ has a part that is on one bone: its animations move a sword or a shield by it, not by the hand.
struct Home {
    bone: usize,
    ends: [[f32; 3]; 2],
}

impl Home {
    fn of(parts: &[StillPart]) -> Option<Home> {
        let mut points = parts.iter().flat_map(|p| &p.points);
        let first = points.next()?;
        let [(bone, _)] = first.weights[..] else { return None };
        let mut home = Home { bone, ends: [first.place; 2] };
        for p in points {
            if p.weights.len() != 1 || p.weights[0].0 != bone {
                return None;
            }
            home.ends = reach(home.ends, p.place);
        }
        Some(home)
    }
    /// `points` moved onto its bone; `fit`: as large as Project+'s, and where it is.
    fn take(&self, points: &mut [hang::Hung], fit: bool) {
        let Some(first) = points.first().map(|p| [p.place; 2]) else { return };
        let ends = points.iter().fold(first, |ends, p| reach(ends, p.place));
        let size = |e: &[[f32; 3]; 2]| (0..3).map(|k| e[1][k] - e[0][k]).fold(0.0, f32::max);
        let middle = |e: &[[f32; 3]; 2], k: usize| (e[0][k] + e[1][k]) / 2.0;
        let larger = size(&self.ends) / size(&ends).max(0.01);
        for p in points {
            p.weights = vec![(self.bone, 1.0)];
            if fit {
                p.place = std::array::from_fn(|k| (p.place[k] - middle(&ends, k)) * larger + middle(&self.ends, k));
            }
        }
    }
}

fn reach(ends: [[f32; 3]; 2], to: [f32; 3]) -> [[f32; 3]; 2] {
    [std::array::from_fn(|k| ends[0][k].min(to[k])), std::array::from_fn(|k| ends[1][k].max(to[k]))]
}

fn body_of(source: &Source, kept: &Stock, (own, has_palette, homes): Own, first: usize, side: u32, out: &mut Converted) -> Result<(Vec<u8>, Vec<NewSub>), String> {
    let (dat, fighter) = (Dat::open(source.file)?, source.fighter);
    let body = dat.body()?;
    let hanger = hang::Hanger::new(fighter, &body.joints, &kept.bones)?;
    out.bones_matched += hanger.named;
    out.notes.extend(body.notes.iter().cloned());
    let hidden = fighter.hidden(source.colour, body.objects);
    let parts: Vec<&Part> = body.parts.iter().filter(|p| !hidden.contains(&p.number) && !material::is_clear(p)).collect();
    if parts.is_empty() {
        return Err("The Melee costume shows nothing.".into());
    }

    let short = fighter.name;
    let mut textures = Textures::default();
    let mut texture_of: HashMap<dat::Texture, Option<usize>> = HashMap::new();
    for l in parts.iter().flat_map(|p| &p.material.layers) {
        if texture_of.contains_key(&l.texture) {
            continue;
        }
        let t = &l.texture;
        let made = dat.pixels(t).ok().map(|(pixels, palette)| {
            let name = format!("Fit{short}Melee{:02}", first + textures.files.len());
            let palette = palette.zip(t.palette).map(|(colours, (format, _, _))| {
                let colours: Vec<u16> = colours.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                build_plt0(format, &colours)
            });
            let whole = build_tex0(t.format, t.width, t.height, pixels);
            let (image, palette) = smaller(&whole, palette.as_deref(), side).map_or((whole, palette), |image| (image, None));
            textures.of_model.push(Texture { name: name.clone(), has_palette: palette.is_some() });
            textures.files.push((name.into_bytes(), Some(image), palette));
            textures.files.len() - 1
        });
        if made.is_none() {
            out.notes.push("a texture couldn't be read and was left out".into());
        }
        texture_of.insert(t.clone(), made);
    }
    let steel = textures.of_model.len();
    textures.of_model.push(Texture { name: STEEL.into(), has_palette: false });

    let has_pictures = fighter.shown.iter().any(|(_, kind, objects)| *kind == As::Figure && parts.iter().any(|p| objects.contains(&p.number) && !p.material.layers.is_empty()));
    let mut looks: Vec<(String, material::Look)> = Vec::new();
    let mut look_of: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut meshes = Vec::new();
    // Each part with what shows it. (Lines first. They leave no depth, or they'd cut through the figure; so once more at
    // the end, as depth alone, for what the game draws after him.)
    let bone = |name: &str| kept.bones.iter().position(|b| b.name == name);
    let mut drawn: Vec<(&Part, As, usize, u8)> = Vec::new();
    for &part in &parts {
        let before = drawn.len();
        for (shown_by, kind, _) in fighter.shown.iter().filter(|s| s.2.contains(&part.number)) {
            let Some(shown_by) = bone(shown_by) else { continue };
            // (Project+'s own numbers.)
            match kind {
                As::Itself | As::Fitted => drawn.push((part, *kind, shown_by, 0)),
                As::Figure => drawn.push((part, *kind, shown_by, 5)),
                As::Line => drawn.extend([1, DEPTH_ALONE].map(|turn| (part, *kind, shown_by, turn))),
            }
        }
        if drawn.len() == before {
            drawn.push((part, As::Itself, 0, 0));
        }
    }
    drawn.sort_by_key(|d| d.3);
    // (What is fitted is so as one, of however many parts it is.)
    let mut hung: Vec<Vec<hang::Hung>> = drawn.iter().map(|d| hanger.hang(&body, d.0)).collect();
    for (name, kind, _) in fighter.shown.iter().filter(|s| matches!(s.1, As::Itself | As::Fitted)) {
        let (Some(home), Some(shown_by)) = (homes.get(name), bone(name)) else { continue };
        let of: Vec<usize> = (0..drawn.len()).filter(|&i| drawn[i].2 == shown_by && drawn[i].1 == *kind).collect();
        let mut all: Vec<hang::Hung> = of.iter().flat_map(|&i| std::mem::take(&mut hung[i])).collect();
        home.take(&mut all, *kind == As::Fitted);
        for i in of {
            hung[i] = all.drain(..drawn[i].0.points.len()).collect();
        }
    }
    let mut hung = hung.into_iter();
    for (part, kind, shown_by, turn) in drawn {
        let mut material = part.material.clone();
        if matches!(kind, As::Figure | As::Line) {
            // A flat figure without light on a larger one, which is the line around it: the line first, and the figure over
            // it wherever the two are. The figure is its costume's colour with a pale line, unless it has pictures on it:
            // then those, and black.
            // (Where the light falls on them, Melee turns the two around: Greg Heffley is white with black lines.)
            let turned = material.mode & material::LIT != 0;
            material.diffuse = match (material.layers.is_empty(), kind == As::Line) {
                (false, _) => [255; 4],
                (true, true) if has_pictures || turned => [0, 0, 0, 255],
                (true, false) if turned => [255; 4],
                (true, true) => [0xB4, 0xB4, 0xB4, 255],
                (true, false) => flat_colour(source.colour),
            };
            material.mode &= !(material::LIT | material::POINT_COLOURS);
            if kind == As::Line {
                material.mode |= material::NO_DEPTH;
            }
            if turn == DEPTH_ALONE {
                material.mode &= !material::NO_DEPTH;
                material.pixels = Some(material::DEPTH_ALONE);
                material.layers.clear();
            }
        }
        let look = material::look(&material, part.cull, |l| texture_of.get(&l.texture).copied().flatten());
        // (Coordinates of the second set, where a texture goes by them: GX_TG_TEX1.)
        let uvs = look.uvs.iter().map(|l| part.points.iter().map(|p| placed(l, p.uv[usize::from(l.source == 5)])).collect()).collect();
        let mut key = look.record();
        key.extend_from_slice(&look.shader);
        look.refs.iter().for_each(|r| key.extend_from_slice(&(r.texture as u32).to_be_bytes()));
        let next = looks.len();
        let number = *look_of.entry(key).or_insert(next);
        if number == next {
            looks.push((format!("Fit{short}Melee{next}"), look));
        }
        meshes.push(Mesh {
            look: number,
            shown_by,
            turn,
            points: hung.next().unwrap_or_default(),
            colours: part.points.iter().map(|p| material::point_colour(&material, p.colour)).collect(),
            uvs,
            triangles: part.triangles.clone(),
        });
    }
    for part in own {
        let texture = textures.of_model.iter().position(|t| t.name == part.texture).unwrap_or_else(|| {
            textures.of_model.push(Texture { name: part.texture.clone(), has_palette: has_palette(&part.texture) });
            textures.of_model.len() - 1
        });
        let material = Material::pictured(part.wrap);
        let look = material::look(&material, 2, |_| Some(texture));
        looks.push((format!("Fit{short}Own{}", looks.len()), look));
        meshes.push(Mesh {
            look: looks.len() - 1,
            shown_by: part.shown_by,
            turn: 0,
            colours: part.points.iter().map(|_| material::point_colour(&material, [255; 4])).collect(),
            uvs: vec![part.points.iter().map(|p| p.uv).collect()],
            points: part.points.iter().map(|p| hang::Hung { place: p.place, normal: p.normal, weights: p.weights.clone() }).collect(),
            triangles: part.triangles.clone(),
        });
    }
    let meshes = joined(meshes);
    let steels: Vec<_> = looks.iter().map(|(name, l)| (format!("{name}_ExtMtl"), material::steel(l, steel))).collect();
    looks.extend(steels);
    out.triangles += meshes.iter().map(|m| m.triangles.len()).sum::<usize>();
    Ok((model::write(kept, &meshes, &looks, &textures.of_model)?, textures.files))
}

/// Parts of one look as one: fewer things to draw. Those seen through keep their order.
fn joined(meshes: Vec<Mesh>) -> Vec<Mesh> {
    let mut out: Vec<Mesh> = Vec::new();
    for m in meshes {
        match out.last_mut().filter(|o| o.look == m.look && o.shown_by == m.shown_by && o.points.len() + m.points.len() < 20_000) {
            Some(o) => {
                let first = o.points.len() as u32;
                o.points.extend(m.points);
                o.colours.extend(m.colours);
                o.uvs.iter_mut().zip(m.uvs).for_each(|(a, b)| a.extend(b));
                o.triangles.extend(m.triangles.iter().map(|t| t.map(|p| p + first)));
            }
            None => out.push(m),
        }
    }
    out
}
