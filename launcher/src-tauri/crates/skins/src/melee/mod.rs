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
mod props;
#[cfg(test)]
mod tests;

use crate::brres_edit::{apart, of_subs, read_group, NewSub};
use costume_render::parts::StillPart;
use dat::{Dat, Layer, Material, Part};
use fighters::{As, MeleeFighter};
pub use find::{costumes, is_costume, who, whose, Costume, MAX_FILE};
use model::{Mesh, Stock, Texture};
use crate::extra_slots::Image;
use crate::texture_encode::{encode, scaled};
use ppo_brawl_assets::formats::brres::{build_plt0, build_tex0, decode_tex0, parse_plt0, parse_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use std::collections::HashMap;

/// Counted up when the same file becomes another costume than before: those kept are made again.
pub const VERSION: u32 = 3;
/// The turn of a part that is there for its depth alone.
const DEPTH_ALONE: u8 = 10;
/// The bones that show what Melee has in files of its own: Fox's and Falco's blasters at their sides, Ness's bat. They
/// stay Project+'s, unless the skin has its own.
const STAYS: [&str; 2] = ["BlasterM", "NormalBatM"];
/// The Metal Box's texture, which is the game's own.
const STEEL: &str = "metal00";
/// What the names of a model's steel materials end with.
const STEEL_COPY: &str = "_ExtMtl";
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
    /// The fighter's own file, when the skin has one: what the fighter holds and throws, and Mr. Game & Watch's colours.
    /// Without a costume `file` is it too: Project+'s own body, in those colours.
    pub props: Option<&'a [u8]>,
}

/// What a fighter's own file has in the places of the tables' props, as `tables.txt` knows Melee's own by.
pub fn prints(file: &[u8]) -> Vec<(usize, String)> {
    let Ok(dat) = Dat::open(file) else { return Vec::new() };
    (0..16).filter_map(|i| Some((i, format!("{:08x}", dat.prop(i).ok()??.print)))).collect()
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
    let of_textures = |e: &Entry| folders(&e.data).is_ok_and(|f| f.iter().any(|f| f.0 == TEXTURES) && f.iter().all(|f| f.0 != MODELS));
    let mut files = props::Files { has_bodys: entries.iter().any(of_textures), ..Default::default() };
    let mut replaced = Vec::new();
    let old = match entries.iter().find(|e| of_textures(e)) {
        Some(e) => apart(&e.data).ok_or_else(bad)?,
        None => Vec::new(),
    };
    let mut others: Vec<Vec<u8>> = Vec::new();
    for source in sources {
        let own_file = source.props.map(Dat::open).transpose()?;
        let things = props::Things::read(source.fighter, own_file.as_ref())?;
        out.notes.extend(things.notes.iter().cloned());
        let alone = source.props == Some(source.file);
        let mut colours = Colours::of(source, things.colours);
        // (The bodies come first, before shadows and what a fighter throws.)
        let body = if source.fighter.code == "Nn" { 1 } else { 0 };
        let models = entries.iter().enumerate().filter_map(|(i, e)| Some((i, folders(&e.data).ok()?.iter().find(|f| f.0 == MODELS)?.1.first()?.clone())));
        let (at, (name, model)) = models.clone().nth(body).ok_or_else(bad)?;
        if alone {
            props::put(&things, &mut entries, source.fighter.name, side, &colours, &mut files, &mut replaced, &mut out)?;
            props::paint(&mut entries, &colours);
            continue;
        }
        let kept = Stock::read(&entries[at].data, model, name)?;
        // What Melee has in files of its own, and Project+ in the costume's.
        let own: Vec<_> = STAYS.iter().filter(|_| things.changed.is_empty()).flat_map(|bone| costume_render::parts::shown_by(&entries[at].data, model, bone)).collect();
        let homes = source.fighter.shown.iter().filter_map(|(bone, ..)| Some((*bone, Home::of(&costume_render::parts::shown_by(&entries[at].data, model, bone))?))).collect();
        others.extend(own.iter().map(|p| p.texture.clone().into_bytes()));
        let has_palette = |name: &str| old.iter().any(|t| t.0 == name.as_bytes() && t.2.is_some());
        let (brres, textures) = body_of(source, &kept, (&own, &has_palette, &homes), &things, &mut colours, files.count(), side, &mut out)?;
        entries[at].data = brres;
        files.of_body.extend(textures);
        replaced.push(at);
        props::put(&things, &mut entries, source.fighter.name, side, &colours, &mut files, &mut replaced, &mut out)?;
        props::paint(&mut entries, &colours);
    }

    // The textures of the bodies they were of are left out; what other models of the costume use stays.
    others.extend(entries.iter().enumerate().filter(|(i, _)| !replaced.contains(i)).flat_map(|(_, e)| used_textures(&e.data).unwrap_or_default()));
    match entries.iter().position(of_textures) {
        Some(place) => {
            files.of_body.extend(old.into_iter().filter(|t| others.contains(&t.0)));
            entries[place].data = of_subs(&files.of_body);
        }
        // (Mr. Game & Watch has none.)
        None if files.of_body.is_empty() => {}
        None => {
            let body = entries.iter().position(|e| folders(&e.data).is_ok_and(|f| f.iter().any(|f| f.0 == MODELS))).ok_or_else(bad)?;
            let (place, mut header) = (body + 1, entries[body].header);
            header[..2].copy_from_slice(&3u16.to_be_bytes());
            entries.insert(place, Entry { header, data: of_subs(&files.of_body) });
        }
    }
    files.insert(&mut entries);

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

/// The colours of Mr. Game & Watch and of the line around him, which Melee has in his own file and not in the costume's.
pub(crate) struct Colours {
    figure: [u8; 4],
    line: [u8; 4],
    /// What his file says of the line is so much of it that no picture on it is seen.
    covers: bool,
    /// His own file says them. Else they are Melee's own, or a guess by how the costume is made.
    told: bool,
    /// The costume has pictures, and no file says what goes with them.
    unknown: bool,
}

impl Colours {
    fn of(source: &Source, told: Option<dat::FlatColours>) -> Colours {
        let number = ["Nr", "Re", "Bu", "Gr"].iter().position(|c| *c == source.colour).unwrap_or(0);
        let (figures, over) = told.unwrap_or((find::FLAT, find::FLAT_LINE));
        let [r, g, b, _] = figures[number];
        let (figure, much) = ([r, g, b, 255], u32::from(over[3]));
        let mixed = |k: usize| ((u32::from(figure[k]) * (255 - much) + u32::from(over[k]) * much) / 255) as u8;
        Colours { figure, line: [mixed(0), mixed(1), mixed(2), 255], covers: told.is_some() && much >= 0x80, told: told.is_some(), unknown: false }
    }

    /// What the costume itself shows of them, when no file tells.
    fn guess(&mut self, fighter: &MeleeFighter, parts: &[&Part]) {
        let is = |kind: As, p: &Part| fighter.shown.iter().any(|s| s.1 == kind && s.2.contains(&p.number));
        if self.told {
            return;
        }
        self.unknown = parts.iter().any(|p| is(As::Figure, p) && !p.material.layers.is_empty());
        // (Where the light falls on them, Melee turns the two around: Greg Heffley is white with black lines.)
        let turned = |kind| parts.iter().any(|p| is(kind, p) && p.material.mode & material::LIT != 0);
        if turned(As::Figure) {
            self.figure = [255; 4];
        }
        if self.unknown || turned(As::Line) {
            self.line = [0, 0, 0, 255];
        }
    }

    /// The material of a flat figure without light on a larger one, which is the line around it: the line first, and the
    /// figure over it wherever the two are. (Both are seen from either side, whichever one the author made.)
    fn on(&self, material: &mut Material, kind: As, turn: u8) {
        if kind == As::Line && self.covers {
            material.layers.clear();
        }
        material.diffuse = match (material.layers.is_empty(), kind == As::Line) {
            (false, _) => if self.told { self.figure } else { [255; 4] },
            (true, true) => self.line,
            (true, false) => self.figure,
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
}

/// The turns a part is drawn at. (Lines first. They leave no depth, or they'd cut through the figure; so once more at the
/// end, as depth alone, for what the game draws after him. Project+'s own numbers.)
fn turns(kind: As) -> &'static [u8] {
    match kind {
        As::Itself | As::Fitted => &[0],
        As::Figure => &[5],
        As::Line => &[1, DEPTH_ALONE],
    }
}

/// The textures of one file's parts: which of the painter's each is.
type Taken = HashMap<dat::Texture, Option<usize>>;

/// Makes the materials and textures of one model.
struct Painter<'a> {
    short: &'a str,
    /// The textures of the costume before this model's.
    first: usize,
    side: u32,
    textures: Textures,
    looks: Vec<(String, material::Look)>,
    look_of: HashMap<Vec<u8>, usize>,
}

impl<'a> Painter<'a> {
    fn new(short: &'a str, first: usize, side: u32) -> Painter<'a> {
        Painter { short, first, side, textures: Textures::default(), looks: Vec::new(), look_of: HashMap::new() }
    }

    fn take<'p>(&mut self, dat: &Dat, parts: impl Iterator<Item = &'p Part>, notes: &mut Vec<String>) -> Taken {
        let mut taken = Taken::new();
        for l in parts.flat_map(|p| &p.material.layers) {
            if taken.contains_key(&l.texture) {
                continue;
            }
            let t = &l.texture;
            let made = dat.pixels(t).ok().map(|(pixels, palette)| {
                let name = format!("Fit{}Melee{:02}", self.short, self.first + self.textures.files.len());
                let palette = palette.zip(t.palette).map(|(colours, (format, _, _))| {
                    let colours: Vec<u16> = colours.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    build_plt0(format, &colours)
                });
                let whole = build_tex0(t.format, t.width, t.height, pixels);
                let (image, palette) = smaller(&whole, palette.as_deref(), self.side).map_or((whole, palette), |image| (image, None));
                self.textures.of_model.push(Texture { name: name.clone(), has_palette: palette.is_some() });
                self.textures.files.push((name.into_bytes(), Some(image), palette));
                self.textures.of_model.len() - 1
            });
            if made.is_none() {
                notes.push("a texture couldn't be read and was left out".into());
            }
            taken.insert(t.clone(), made);
        }
        taken
    }

    #[expect(clippy::too_many_arguments, reason = "what one mesh is made of")]
    fn mesh(&mut self, taken: &Taken, material: &Material, part: &Part, cull: u32, points: Vec<hang::Hung>, shown_by: usize, turn: u8) -> Mesh {
        let look = material::look(material, cull, |l| taken.get(&l.texture).copied().flatten());
        // (Coordinates of the second set, where a texture goes by them: GX_TG_TEX1.)
        let uvs = look.uvs.iter().map(|l| part.points.iter().map(|p| placed(l, p.uv[usize::from(l.source == 5)])).collect()).collect();
        let mut key = look.record();
        key.extend_from_slice(&look.shader);
        look.refs.iter().for_each(|r| key.extend_from_slice(&(r.texture as u32).to_be_bytes()));
        let next = self.looks.len();
        let number = *self.look_of.entry(key).or_insert(next);
        if number == next {
            self.looks.push((format!("Fit{}Melee{next}", self.short), look));
        }
        let colours = part.points.iter().map(|p| material::point_colour(material, p.colour)).collect();
        Mesh { look: number, shown_by, turn, points, colours, uvs, triangles: part.triangles.clone() }
    }

    /// The model and the textures. `steel`: with the copies of its materials the Metal Box shows.
    fn model(mut self, kept: &Stock, meshes: Vec<Mesh>, steel: bool, triangles: &mut usize) -> Result<(Vec<u8>, Vec<NewSub>), String> {
        let meshes = joined(meshes);
        if steel {
            let number = self.textures.of_model.len();
            self.textures.of_model.push(Texture { name: STEEL.into(), has_palette: false });
            let steels: Vec<_> = self.looks.iter().map(|(name, l)| (format!("{name}{STEEL_COPY}"), material::steel(l, number))).collect();
            self.looks.extend(steels);
        }
        *triangles += meshes.iter().map(|m| m.triangles.len()).sum::<usize>();
        Ok((model::write(kept, &meshes, &self.looks, &self.textures.of_model)?, self.textures.files))
    }
}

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

/// One body: its BRRES and its textures, which are numbered from `first`.
#[expect(clippy::too_many_arguments, reason = "what one body is made of")]
fn body_of(source: &Source, kept: &Stock, (own, has_palette, homes): Own, things: &props::Things, colours: &mut Colours, first: usize, side: u32, out: &mut Converted) -> Result<(Vec<u8>, Vec<NewSub>), String> {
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
    colours.guess(fighter, &parts);

    let mut painter = Painter::new(fighter.name, first, side);
    let taken = painter.take(&dat, parts.iter().copied(), &mut out.notes);
    // Each part with what shows it.
    let bone = |name: &str| kept.bones.iter().position(|b| b.name == name);
    // A figure with pictures on it is flat, and all of it lies in one plane: what is over what, such as an eye over a face,
    // is the order of its parts alone. So, as with the lines, no part of it leaves any depth before all of it is there.
    let is_figure = |p: &&Part| fighter.shown.iter().any(|s| s.1 == As::Figure && s.2.contains(&p.number));
    let by_order = parts.iter().filter(|p| is_figure(p)).any(|p| !p.material.layers.is_empty());
    let mut drawn: Vec<(&Part, As, usize, u8)> = Vec::new();
    for &part in &parts {
        let before = drawn.len();
        for (shown_by, kind, _) in fighter.shown.iter().filter(|s| s.2.contains(&part.number)) {
            let Some(shown_by) = bone(shown_by) else { continue };
            let turns = match kind {
                As::Figure if by_order && part.material.seen_through() => &[5],
                As::Figure if by_order => [5, DEPTH_ALONE].as_slice(),
                _ => turns(*kind),
            };
            drawn.extend(turns.iter().map(|&turn| (part, *kind, shown_by, turn)));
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
    let mut meshes = Vec::new();
    for ((part, kind, shown_by, turn), points) in drawn.into_iter().zip(hung) {
        let (mut material, mut cull) = (part.material.clone(), part.cull);
        if matches!(kind, As::Figure | As::Line) {
            colours.on(&mut material, kind, turn);
            // Plain shapes show from both sides, whichever way he faces; a picture's own side is meant.
            if material.layers.is_empty() {
                cull = 0;
            }
        }
        if by_order && kind == As::Figure && turn != DEPTH_ALONE {
            material.in_order = true;
        }
        meshes.push(painter.mesh(&taken, &material, part, cull, points, shown_by, turn));
    }
    for (prop, of) in things.changed.iter().filter(|(p, _)| p.model == "-") {
        meshes.extend(props::pieces(&mut painter, things, prop, of, None, kept, colours, out));
    }
    for part in own {
        let textures = &mut painter.textures;
        let texture = textures.of_model.iter().position(|t| t.name == part.texture).unwrap_or_else(|| {
            textures.of_model.push(Texture { name: part.texture.clone(), has_palette: has_palette(&part.texture) });
            textures.of_model.len() - 1
        });
        let material = Material::pictured(part.wrap);
        let look = material::look(&material, 2, |_| Some(texture));
        let number = painter.looks.len();
        painter.looks.push((format!("Fit{}Own{number}", fighter.name), look));
        meshes.push(Mesh {
            look: number,
            shown_by: part.shown_by,
            turn: 0,
            colours: part.points.iter().map(|_| material::point_colour(&material, [255; 4])).collect(),
            uvs: vec![part.points.iter().map(|p| p.uv).collect()],
            points: part.points.iter().map(|p| hang::Hung { place: p.place, normal: p.normal, weights: p.weights.clone() }).collect(),
            triangles: part.triangles.clone(),
        });
    }
    painter.model(kept, meshes, true, &mut out.triangles)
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
