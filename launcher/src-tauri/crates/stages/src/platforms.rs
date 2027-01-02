//! A skin's own platforms on the stock stage's (docs/design/stages.md §2, "The skin's platform on the stock one").
//!
//! Where a skin's platform goes another way than the stock one, `fit.rs` folds it away and the stock one is drawn. Here
//! the stock platform's model gets what the skin draws on its own: the bones, which the game plays by, and the animations
//! stay the stock file's bytes, and only the lists of what is drawn are other ones. What can't be taken over leaves the
//! file as it was.

use crate::check::{self, card_path};
use crate::collision::{self, Binding, Line};
use crate::fit::{is_seen, Read};
use crate::layouts::Layout;
use crate::model::Models;
use crate::pac::{Archive, Entry, StageFile, MODEL, TEXTURE};
use crate::scenery::{group, i32_at, models_of, places, points, put, shifted, u16_at, Place};
use costume_render::bones_at_start;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::build_brres;
use ppo_skins::brres_edit::{dict_tree, only, sizes};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// A model's lists, by their number before furs came in (version 10).
const BONES: usize = 1;
const POINTS: usize = 2;
const COORDINATES: usize = 5;
const MATERIALS: usize = 6;
const SHADERS: usize = 7;
const OBJECTS: usize = 8;
const TEXTURES: usize = 9;
const PALETTES: usize = 10;
const LISTS: usize = 11;

/// How near a bone of a skin's has to be to one of its platform's to be the same by another name.
const NEAR: f32 = 5.0;
/// What is further than this from the platform isn't its.
const AROUND: f32 = 100.0;
/// Ground that is nearer than this to where the stock one is stays there.
const LITTLE: f32 = 0.3;
/// A turn or a size this little off is none.
const SAME: f32 = 1e-3;

/// As [`check::dressed`], with the skin's own platforms where it has the stock stage's.
pub fn dressed(root: &str, vol: &Fat32Volume, layout: &Layout, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = check::dressed(root, vol, layout, bytes)?;
    for (file, made) in &mut out {
        let stock = vol.read_file(&card_path(root, file)).ok();
        if let Some(own) = stock.and_then(|stock| with_own(made, &stock, bytes, (layout.place.room, layout.place.shown))) {
            *made = own;
        }
    }
    Ok(out)
}

/// The stage file `made` of `stock` and `skin`, with the skin's platforms drawn on the stock ones it has. None when there is
/// nothing to take over, or it can't be. `most`: the room for the file, and for its models once they are shown.
fn with_own(made: &[u8], stock: &[u8], skin: &[u8], most: (usize, usize)) -> Option<Vec<u8>> {
    let file = StageFile::read(made)?;
    let (stock, skin) = (StageFile::read(stock)?.stage, StageFile::read(skin)?.stage);
    let mut stage = file.stage.clone();
    let own = Skin { folded: folded(&skin, &stage), ground: ground(&skin) };
    if own.folded.is_empty() {
        return None;
    }
    let ground = ground(&stock);
    let mut names = BTreeSet::new();
    for e in stage.entries.iter_mut().filter(|e| e.kind == MODEL && !e.data.is_empty()) {
        // (The stock platform that is drawn as it is has the stock file's bytes.)
        let Some(was) = stock.find(e.key()).filter(|s| s.data == e.data).and_then(Entry::unpacked) else { continue };
        if !Models::read(&was).is_some_and(|m| m.draws && ground.iter().any(|g| m.has_bone(&g.on.model, &g.on.bone))) {
            continue;
        }
        if let Some((new, used)) = drawn_with(&was, &ground, &own) {
            e.data = new.into();
            names.extend(used);
        }
    }
    if names.is_empty() && stage == file.stage {
        return None;
    }
    drop_unused(&mut stage, &stock, &skin);
    bring_textures(&mut stage, &own.folded, &names);
    let size = stage.write().len();
    let out = file.with(&stage, None);
    (size <= most.0 && Read::new(&out)?.outline.built() <= most.1).then_some(out)
}

/// What is needed of a skin.
struct Skin {
    folded: Vec<Folded>,
    ground: Vec<Ground>,
}

/// A bone that ground of a stage's hangs on.
struct Ground {
    on: Binding,
    /// Its floors with every bone at rest, and the middle of them where the bone has it.
    floors: Vec<Line>,
    middle: Option<(f32, f32)>,
}

fn ground(stage: &Archive) -> Vec<Ground> {
    let models: Vec<Models> = stage.entries.iter().filter(|e| is_seen(e, e)).filter_map(|e| Models::read(&e.unpacked()?)).collect();
    let all = collision::read(stage);
    let at_rest = all.at_rest(|b, p| models.iter().find_map(|m| m.place(&b.model, &b.bone, p)));
    let floors = |lines: &[Line], n: usize| lines.iter().filter(|l| l.floor && l.bound == Some(n)).copied().collect::<Vec<_>>();
    let middle = |of: Vec<Line>| {
        let ends = || of.iter().flat_map(|l| [l.from, l.to]);
        let (low, high) = ends().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let top = ends().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        (!of.is_empty()).then_some(((low + high) / 2.0, top))
    };
    all.bound.iter().enumerate().map(|(n, b)| Ground { on: b.clone(), floors: floors(&at_rest, n), middle: middle(floors(&all.lines, n)) }).collect()
}

/// A model file of the skin's that something was folded in, and the places of the bones it was.
struct Folded {
    file: Arc<[u8]>,
    bones: BTreeSet<usize>,
}

/// What of the skin's model files is folded in the stage that was made ([`Models::fold`]: it has no size there).
fn folded(skin: &Archive, made: &Archive) -> Vec<Folded> {
    let files = |a: &Archive| a.entries.iter().filter(|e| e.kind == MODEL && !e.data.is_empty()).filter_map(Entry::unpacked).filter(|b| b.starts_with(b"bres")).collect::<Vec<_>>();
    let theirs = files(made);
    let one = |file: Arc<[u8]>| {
        let models = models_of(&file)?;
        // (The same file, but for the bones that were folded, and names behind it.)
        let is = |m: &&Arc<[u8]>| m.len() > file.len() && models_of(m).as_ref() == Some(&models) && m.iter().zip(file.iter()).filter(|(a, b)| a != b).count() < 0x40 + file.len() / 50;
        let now = theirs.iter().find(is)?;
        let all = models.iter().filter_map(|m| listed(&file, *m, BONES)).flatten().map(|(_, at)| at);
        let has_size = |b: &[u8], at: usize| b.get(at + 0x20..at + 0x2C).is_some_and(|s| s.iter().any(|v| *v != 0));
        let bones: BTreeSet<usize> = all.filter(|at| has_size(&file, *at) && !has_size(now, *at)).collect();
        (!bones.is_empty()).then_some(Folded { file, bones })
    };
    files(skin).into_iter().filter_map(one).collect()
}

/// Adds the textures `names` that the skin has in its models' own files, where no model of another file finds them.
fn bring_textures(stage: &mut Archive, folded: &[Folded], names: &BTreeSet<String>) {
    let there: BTreeSet<String> = stage.entries.iter().filter(|e| e.kind == TEXTURE).filter_map(|e| sizes(&e.unpacked()?)).flatten().map(|(name, _)| name).collect();
    let (mut textures, mut palettes) = (BTreeMap::new(), BTreeMap::new());
    for f in folded {
        let folders = group(&f.file, usize::from(u16_at(&f.file, 0x0C).unwrap_or(0)) + 8).unwrap_or_default();
        for (folder, at) in folders {
            let to = match folder.as_str() {
                "Textures(NW4R)" => &mut textures,
                "Palettes(NW4R)" => &mut palettes,
                _ => continue,
            };
            for (name, at) in group(&f.file, at).unwrap_or_default().into_iter().filter(|(name, _)| names.contains(name) && !there.contains(name)) {
                let end = i32_at(&f.file, at + 4).and_then(|size| shifted(at, size));
                if let Some(data) = end.and_then(|end| f.file.get(at..end)) {
                    to.entry(name).or_insert_with(|| data.to_vec());
                }
            }
        }
    }
    let Some(last) = stage.entries.iter().rposition(|e| e.kind == TEXTURE).filter(|_| !textures.is_empty()) else { return };
    let index = stage.entries.iter().filter(|e| e.kind == TEXTURE).map(|e| e.index + 1).max().unwrap_or(0);
    fn listed(of: &BTreeMap<String, Vec<u8>>) -> Vec<(&str, Vec<u8>)> {
        of.iter().map(|(name, data)| (name.as_str(), data.clone())).collect()
    }
    let e = Entry { index, redirect: -1, data: build_brres(&listed(&textures), &listed(&palettes)).into(), ..stage.entries[last].clone() };
    stage.entries.insert(last + 1, e);
    for e in stage.entries.iter_mut().filter(|e| usize::try_from(e.redirect).is_ok_and(|to| to > last)) {
        e.redirect += 1;
    }
}

/// Leaves out the stock stage's textures that no model of it needs any more.
fn drop_unused(stage: &mut Archive, stock: &Archive, skin: &Archive) {
    let after = skin.entries.iter().filter(|e| e.kind == TEXTURE).map(|e| e.index + 1).max().unwrap_or(0);
    let left: Vec<Models> = stage.entries.iter().filter(|e| e.kind == MODEL && !e.data.is_empty() && stock.find(e.key()).is_some_and(|s| s.data == e.data)).filter_map(|e| Models::read(&e.unpacked()?)).filter(|m| m.draws).collect();
    let uses = |name: &str| left.iter().any(|m| m.textures.as_ref().is_none_or(|own| own.contains(name)));
    let mut gone = Vec::new();
    for (n, e) in stage.entries.iter_mut().enumerate().filter(|(_, e)| e.kind == TEXTURE && e.index >= after && !e.data.is_empty()) {
        let Some(all) = e.unpacked() else { continue };
        let Some(names) = sizes(&all) else { continue };
        let kept = names.iter().filter(|(name, _)| uses(name)).count();
        if kept == 0 {
            gone.push(n);
        } else if let Some(cut) = (kept < names.len()).then(|| only(&all, uses)).flatten() {
            e.data = cut.into();
        }
    }
    for n in gone.into_iter().rev() {
        stage.entries.remove(n);
        for e in stage.entries.iter_mut().filter(|e| usize::try_from(e.redirect).is_ok_and(|to| to > n)) {
            e.redirect -= 1;
        }
    }
}

/// The `list`th list of the MDL0 at `model`: names, and where each is.
fn listed(b: &[u8], model: usize, list: usize) -> Option<Vec<(String, usize)>> {
    match i32_at(b, model + 0x10 + list * 4)? {
        0 => Some(Vec::new()),
        at => group(b, shifted(model, at)?),
    }
}

/// One thing that a model draws, as its lists say it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Draw {
    /// After all that is solid (`DrawXlu`).
    late: bool,
    material: usize,
    object: usize,
    /// The bone that says whether it is seen, by its number.
    shown_by: usize,
    order: u8,
}

fn draws(b: &[u8], model: usize) -> Option<Vec<Draw>> {
    let mut out = Vec::new();
    for (name, mut at) in listed(b, model, 0)?.into_iter().filter(|(name, _)| name.starts_with("Draw")) {
        loop {
            match *b.get(at)? {
                1 => break,
                4 => {
                    let n = |k: usize| u16_at(b, at + k).map(usize::from);
                    out.push(Draw { late: name == "DrawXlu", material: n(1)?, object: n(3)?, shown_by: n(5)?, order: *b.get(at + 7)? });
                    at += 8;
                }
                0 => at += 1,
                _ => return None,
            }
        }
    }
    Some(out)
}

/// How a skin's points go onto a stock bone: times this, and then this much on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shift {
    times: [f32; 3],
    on: [f32; 3],
}

impl Shift {
    const NONE: Shift = Shift { times: [1.0; 3], on: [0.0; 3] };

    fn of(self, p: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|k| p[k] * self.times[k] + self.on[k])
    }
}

/// How large a bone is, along each of its axes.
fn size_of(at: &Place) -> [f32; 3] {
    [0, 1, 2].map(|k| at[k].iter().map(|v| v * v).sum::<f32>().sqrt())
}

/// Where `of` is as `on` has it. None when it is turned another way.
fn within(of: &Place, on: &Place) -> Option<Shift> {
    let size = size_of(on);
    if size.iter().any(|s| *s < SAME) {
        return None;
    }
    // (A bone's axes stand upright on each other, so each says its own share.)
    let share = |k: usize, v: [f32; 3]| (0..3).map(|j| on[k][j] * v[j]).sum::<f32>() / (size[k] * size[k]);
    let is_turned = (0..3).any(|k| (0..3).any(|j| j != k && share(k, of[j]).abs() > SAME * 10.0));
    let way: [f32; 3] = [0, 1, 2].map(|k| of[3][k] - on[3][k]);
    (!is_turned).then(|| Shift { times: [0, 1, 2].map(|k| share(k, of[k])), on: [0, 1, 2].map(|k| share(k, way)) })
}

/// A model of a stage's with its bones as its animation starts. (Many makers leave a platform at rest anywhere, and only
/// the animation puts it where it belongs.)
struct Posed {
    /// Names, and where each is in the file and in the stage.
    bones: Vec<(String, usize, Place)>,
}

impl Posed {
    fn of(b: &[u8], model: usize) -> Option<Posed> {
        let places = bones_at_start(b, model)?;
        let column = |m: &[f32; 12], k: usize| [m[k], m[4 + k], m[8 + k]];
        let bones = listed(b, model, BONES)?;
        (bones.len() == places.len()).then(|| Posed { bones: bones.into_iter().zip(&places).map(|((name, at), m)| (name, at, [0, 1, 2, 3].map(|k| column(m, k)))).collect() })
    }

    fn get(&self, bone: &str) -> Option<&Place> {
        self.bones.iter().find(|(name, ..)| name == bone).map(|(.., place)| place)
    }

    /// The names of the bone at `at` and of those it hangs on, itself first, and whether one of them is among `folded`.
    fn chain(&self, b: &[u8], at: usize, folded: &BTreeSet<usize>) -> Option<(Vec<&str>, bool)> {
        let (mut names, mut is_folded, mut at) = (Vec::new(), false, at);
        loop {
            names.push(self.bones.iter().find(|(_, o, _)| *o == at)?.0.as_str());
            is_folded |= folded.contains(&at);
            match i32_at(b, at + 0x5C)? {
                0 => return Some((names, is_folded)),
                _ if names.len() > self.bones.len() => return None,
                up => at = shifted(at, up)?,
            }
        }
    }
}

/// An object of the skin's that goes on a stock platform.
struct Part<'a> {
    file: &'a [u8],
    model: usize,
    draw: Draw,
    /// The matrix of the stock bone it hangs on.
    matrix: i32,
    shift: Shift,
}

/// The model file `was` of the stock stage's with the skin's objects that were folded away on the same bones, in the place of
/// its own, and the textures those are drawn with. None when a platform of it would have nothing, or not all.
fn drawn_with(was: &[u8], ground: &[Ground], skin: &Skin) -> Option<(Vec<u8>, BTreeSet<String>)> {
    let (mut out, mut names) = (was.to_vec(), BTreeSet::new());
    for (name, model) in models_named(was) {
        let own: Vec<&Ground> = ground.iter().filter(|g| g.on.model == name).collect();
        let parts = if own.is_empty() { Vec::new() } else { parts(was, model, &own, skin)? };
        for p in &parts {
            names.extend(names_in(p.file, listed(p.file, p.model, MATERIALS)?.get(p.draw.material)?.1)?);
        }
        redraw(&mut out, model, &parts)?;
    }
    Some((out, names))
}

/// What the skin draws for the stock model `model`, whose ground hangs on the bones of `ground`.
fn parts<'a>(stock: &[u8], model: usize, ground: &[&Ground], skin: &'a Skin) -> Option<Vec<Part<'a>>> {
    let version = i32_at(stock, model + 8)?;
    let there = Posed::of(stock, model)?;
    let matrix = |bone: &str| there.bones.iter().find(|(name, ..)| name == bone).and_then(|(_, at, _)| i32_at(stock, at + 0x10));
    // The skin's own model of the platform, for where its bones belong: some models have copies of them for something else.
    let posed: Vec<(&Folded, usize, Posed)> = skin.folded.iter().flat_map(|f| models_of(&f.file).unwrap_or_default().into_iter().filter_map(move |m| Some((f, m, Posed::of(&f.file, m)?)))).collect();
    let named = |f: &Folded, m: usize, name: &str| models_named(&f.file).iter().any(|(n, at)| *at == m && n == name);
    // Which ground of the skin's is which platform: by its bone, or as there is only one of each.
    let only = || skin.ground.first().filter(|_| skin.ground.len() == 1 && ground.len() == 1);
    let pairs: Vec<(&Ground, &Ground)> = ground.iter().filter_map(|t| Some((*t, skin.ground.iter().find(|g| g.on.bone == t.on.bone).or_else(only)?))).collect();
    let is_main = |f: &Folded, m: usize, p: &Posed| pairs.iter().any(|(_, g)| named(f, m, &g.on.model) && p.get(&g.on.bone).is_some());
    let (.., main) = posed.iter().find(|(f, m, p)| is_main(f, *m, p))?;
    let (platform, whole) = pairs.iter().find_map(|(t, g)| Some((*t, *main.get(&g.on.bone)?)))?;
    // Where the skin has the stock platform's bones. (One it doesn't have: as far from the platform as in the stock stage.)
    let here_of = |name: &str| {
        let own = pairs.iter().find(|(t, _)| t.on.bone == name).map_or(name, |(_, g)| &g.on.bone);
        main.get(own).copied().or_else(|| {
            let (mut at, from) = (*there.get(name)?, there.get(&platform.on.bone)?);
            at[3] = [0, 1, 2].map(|k| at[3][k] + whole[3][k] - from[3][k]);
            Some(at)
        })
    };
    let middle = whole[3];
    let mut out = Vec::new();
    for (f, from, own) in &posed {
        let b = &f.file[..];
        let objects = listed(b, *from, OBJECTS)?;
        for draw in draws(b, *from)? {
            let (_, object) = objects.get(draw.object)?;
            // (Several bones hold some, or none.)
            let Some((_, bone, place)) = own.bones.iter().find(|(_, at, _)| i32_at(b, at + 0x10) == i32_at(b, object + 8)) else { continue };
            let Some((chain, is_folded)) = own.chain(b, *bone, &f.bones) else { continue };
            let is_shown = own.bones.iter().any(|(_, at, _)| i32_at(b, at + 0x0C) == i32::try_from(draw.shown_by).ok() && i32_at(b, at + 0x14).is_some_and(|flags| flags & 0x100 != 0));
            if !is_folded || !is_shown {
                continue;
            }
            // (Some models have copies of its bones for something else, far away.)
            let (_, points_at) = listed(b, *from, POINTS)?.get(usize::from(u16_at(b, object + 0x48)?))?.clone();
            let (low, high) = ends(points(b, points_at)?.into_iter().map(|p| put(place, p)));
            if (0..3).any(|k| low[k] > middle[k] + AROUND || high[k] < middle[k] - AROUND) {
                continue;
            }
            // On the bone of its name, or of one it hangs on, that the stock platform has; or on the one that is where it is.
            let both = || there.bones.iter().filter_map(|(name, ..)| Some((name.as_str(), here_of(name)?)));
            let far = |other: &Place| (0..3).map(|k| (place[3][k] - other[3][k]).powi(2)).sum::<f32>().sqrt();
            let nearest = || both().filter(|(_, at)| far(at) < NEAR).min_by(|a, b| far(&a.1).total_cmp(&far(&b.1))).map(|(name, _)| name);
            let on = chain.iter().copied().find(|name| both().any(|(n, _)| n == *name)).or_else(nearest).unwrap_or(&platform.on.bone);
            let (here, stocks) = (here_of(on)?, there.get(on)?);
            if i32_at(b, from + 8)? != version || version >= 10 {
                return None;
            }
            let (mine, theirs) = (size_of(&here), size_of(stocks));
            if theirs.iter().any(|s| *s < SAME) {
                return None;
            }
            let larger = [0, 1, 2].map(|k| mine[k] / theirs[k]);
            let on_it = if here == *place { Shift::NONE } else { within(place, &here)? };
            let mut shift = Shift { times: [0, 1, 2].map(|k| on_it.times[k] * larger[k]), on: [0, 1, 2].map(|k| on_it.on[k] * larger[k]) };
            // Its ground belongs where the stock one's is.
            let way = pairs.iter().find_map(|(t, g)| {
                let (a, b) = (g.middle?, t.middle?);
                let at = within(main.get(&g.on.bone)?, &here)?.of([a.0, a.1, 0.0]);
                let to = within(there.get(&t.on.bone)?, stocks)?.of([b.0, b.1, 0.0]);
                Some([to[0] - at[0] * larger[0], to[1] - at[1] * larger[1]])
            });
            for (k, v) in way.into_iter().flatten().enumerate().filter(|(_, v)| v.abs() > LITTLE) {
                shift.on[k] += v;
            }
            let is_none = shift.times.iter().all(|t| (t - 1.0).abs() < SAME) && shift.on.iter().all(|v| v.abs() < SAME * 10.0);
            out.push(Part { file: b, model: *from, draw, matrix: matrix(on)?, shift: if is_none { Shift::NONE } else { shift } });
        }
    }
    let floors: Vec<Line> = ground.iter().flat_map(|g| &g.floors).copied().collect();
    Some(out).filter(|out| covers(stock, model, out, &floors).unwrap_or(false))
}

/// The lowest and the highest of `points`, along each axis.
fn ends(points: impl Iterator<Item = [f32; 3]>) -> ([f32; 3], [f32; 3]) {
    points.fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(low, high), p| ([0, 1, 2].map(|k| low[k].min(p[k])), [0, 1, 2].map(|k| high[k].max(p[k]))))
}

/// The names of the MDL0s in the BRRES `b`, and where each is.
fn models_named(b: &[u8]) -> Vec<(String, usize)> {
    let of = || group(b, group(b, usize::from(u16_at(b, 0x0C)?) + 8)?.into_iter().find(|(name, _)| name == "3DModels(NW4R)")?.1);
    of().unwrap_or_default()
}

/// Whether what is solid of `parts` is where fighters stand on the stock model `model`: at the height of each of `floors`, and
/// over most of it. (The skin may have folded no more than a rope, or a shadow, and then the stock platform stays.)
fn covers(stock: &[u8], model: usize, parts: &[Part], floors: &[Line]) -> Option<bool> {
    let places = places(stock, model)?;
    let mut boxes = Vec::new();
    for p in parts.iter().filter(|p| !p.draw.late) {
        let (_, object) = *listed(p.file, p.model, OBJECTS)?.get(p.draw.object)?;
        let (_, at) = *listed(p.file, p.model, POINTS)?.get(usize::from(u16_at(p.file, object + 0x48)?))?;
        let place = places.get(&(p.matrix as u32))?;
        let (low, high) = ends(points(p.file, at)?.into_iter().map(|v| put(place, p.shift.of(v))));
        boxes.push(([low[0], high[0]], [low[1], high[1]]));
    }
    let is_over = |l: &Line| {
        let (left, right, y) = (l.from.0.min(l.to.0), l.from.0.max(l.to.0), (l.from.1 + l.to.1) / 2.0);
        let near = boxes.iter().filter(|(_, up)| up[0] - 4.0 < y && y < up[1] + 4.0);
        let (from, to) = near.fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), (x, _)| (a.min(x[0]), b.max(x[1])));
        to.min(right) - from.max(left) >= (right - left) / 2.0
    };
    Some(!boxes.is_empty() && !floors.is_empty() && floors.iter().all(is_over))
}

/// The textures and palettes the material at `at` is drawn with.
fn names_in(b: &[u8], at: usize) -> Option<Vec<String>> {
    Some(layers(b, at)?.into_iter().flat_map(|l| [0, 4].map(|k| named(b, l, l + k))).flatten().collect())
}

/// Where the material at `at` has its textures.
fn layers(b: &[u8], at: usize) -> Option<Vec<usize>> {
    let count = usize::try_from(i32_at(b, at + 0x2C)?).ok().filter(|n| *n <= 8)?;
    let first = if count == 0 { 0 } else { shifted(at, i32_at(b, at + 0x30)?)? };
    Some((0..count).map(|n| first + n * 0x34).collect())
}

/// The name that the number at `at` leads to, counted from `from`.
fn named(b: &[u8], from: usize, at: usize) -> Option<String> {
    let by = i32_at(b, at).filter(|by| *by != 0)?;
    let text = b.get(shifted(from, by)?..)?;
    Some(String::from_utf8_lossy(&text[..text.iter().take(256).position(|c| *c == 0)?]).into_owned())
}

/// Writes more behind a BRRES: new lists for the MDL0 at `model` of it.
struct Writer<'a> {
    out: &'a mut Vec<u8>,
    model: usize,
    /// Where a name has to be known, from where it is counted, and the name.
    names: Vec<(usize, usize, String)>,
    lists: [Vec<(String, usize)>; LISTS],
    /// What of the skin's is there already: by its file, its place and how it was moved.
    known: BTreeMap<(usize, usize, usize, [u32; 6]), usize>,
}

impl Writer<'_> {
    fn put(&mut self, at: usize, v: i32) {
        self.out[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }

    /// From `from` to `to`.
    fn way(from: usize, to: usize) -> Option<i32> {
        i32::try_from(to as i64 - from as i64).ok()
    }

    /// Copies the thing at `at` of `b` (its size is its first number, and its second the way back to its model): it lies in
    /// the graphics chip's lines of 32 bytes as it did.
    fn copy(&mut self, b: &[u8], at: usize) -> Option<usize> {
        let size = usize::try_from(i32_at(b, at)?).ok().filter(|n| *n >= 8)?;
        let bytes = b.get(at..at.checked_add(size)?)?;
        while self.out.len() % 0x20 != at % 0x20 {
            self.out.push(0);
        }
        let new = self.out.len();
        self.out.extend_from_slice(bytes);
        let back = Self::way(new, self.model)?;
        self.put(new + 4, back);
        Some(new)
    }

    /// Adds the thing at `new` to a list, by a name that it alone has there. Answers its number.
    fn list(&mut self, list: usize, name: &str, new: usize) -> usize {
        let own = &mut self.lists[list];
        let is_free = |name: &str| own.iter().all(|(n, _)| n != name);
        let name = (1..).map(|n| if n == 1 { name.to_owned() } else { format!("{name}#{n}") }).find(|n| is_free(n)).unwrap_or_default();
        own.push((name, new));
        own.len() - 1
    }

    /// The points, normals, colours or coordinates at `at`, with the points moved by `shift`.
    fn values(&mut self, p: &Part, list: usize, number: usize) -> Option<i16> {
        let (name, at) = listed(p.file, p.model, list)?.get(number)?.clone();
        let shift = if list == POINTS { p.shift } else { Shift::NONE };
        let key = (p.file.as_ptr() as usize, at, list, [shift.times, shift.on].as_flattened().iter().map(|v| v.to_bits()).collect::<Vec<_>>().try_into().ok()?);
        if let Some(n) = self.known.get(&key) {
            return i16::try_from(*n).ok();
        }
        let new = self.copy(p.file, at)?;
        if shift != Shift::NONE {
            // (Three whole floats each, as every tool writes them.)
            let count = usize::from(u16_at(p.file, at + 0x1E)?);
            if i32_at(p.file, at + 0x14)? != 1 || i32_at(p.file, at + 0x18)? != 4 || *p.file.get(at + 0x1D)? != 12 {
                return None;
            }
            let first = shifted(new, i32_at(p.file, at + 8)?)?;
            // (Before them are their lowest and highest.)
            let corners = (first >= new + 0x38).then_some([new + 0x20, new + 0x2C]);
            for at in corners.into_iter().flatten().chain((0..count).map(|n| first + n * 12)) {
                for k in 0..3 {
                    let v = f32::from_bits(i32_at(self.out, at + k * 4)? as u32);
                    self.put(at + k * 4, (v * shift.times[k] + shift.on[k]).to_bits() as i32);
                }
            }
        }
        let n = self.list(list, &name, new);
        self.put(new + 0x10, n as i32);
        self.names.push((new, new + 0x0C, self.lists[list][n].0.clone()));
        self.known.insert(key, n);
        i16::try_from(n).ok()
    }

    /// The material of `p`, with its shader.
    fn material(&mut self, p: &Part) -> Option<usize> {
        let (name, at) = listed(p.file, p.model, MATERIALS)?.get(p.draw.material)?.clone();
        let key = (p.file.as_ptr() as usize, at, MATERIALS, [0; 6]);
        if let Some(n) = self.known.get(&key) {
            return Some(*n);
        }
        let b = p.file;
        let new = self.copy(b, at)?;
        let n = self.list(MATERIALS, &name, new);
        let name = self.lists[MATERIALS][n].0.clone();
        self.put(new + 0x0C, n as i32);
        self.names.push((new, new + 8, name.clone()));
        for l in layers(b, at)? {
            for k in [0, 4] {
                if let Some(name) = named(b, l, l + k) {
                    self.names.push((l - at + new, l - at + new + k, name));
                }
            }
        }
        // What its maker, or the game's, wrote on it has names too: in a list, and with each of its things.
        if let Some(data) = Some(i32_at(b, at + 0x34)?).filter(|by| *by != 0) {
            let of = shifted(at, data)? + 4;
            for (k, (name, item)) in group(b, of)?.into_iter().enumerate() {
                let (of, item) = (of - at + new, item.checked_sub(at)? + new);
                self.names.push((of, of + 8 + (k + 1) * 16 + 8, name.clone()));
                self.names.push((item, item + 0x10, name));
            }
        }
        let shader = shifted(at, i32_at(b, at + 0x28)?)?;
        let key_of_shader = (b.as_ptr() as usize, shader, SHADERS, [0; 6]);
        let there = match self.known.get(&key_of_shader) {
            Some(there) => *there,
            None => {
                let there = self.copy(b, shader)?;
                let number = self.known.keys().filter(|k| k.2 == SHADERS).count();
                self.put(there + 8, number as i32);
                self.known.insert(key_of_shader, there);
                there
            }
        };
        self.lists[SHADERS].push((name, there));
        let way = Self::way(new, there)?;
        self.put(new + 0x28, way);
        self.known.insert(key, n);
        Some(n)
    }

    fn object(&mut self, p: &Part) -> Option<usize> {
        let (name, at) = listed(p.file, p.model, OBJECTS)?.get(p.draw.object)?.clone();
        let key = (p.file.as_ptr() as usize, at, OBJECTS, [0; 6]);
        if let Some(n) = self.known.get(&key) {
            return Some(*n);
        }
        // Its points, its normals, two lists of colours, and eight of coordinates, each by its number.
        let mut numbers = [-1i16; 12];
        for (k, n) in numbers.iter_mut().enumerate() {
            let list = [POINTS, 3, 4, 4].get(k).copied().unwrap_or(COORDINATES);
            if let Ok(number) = usize::try_from(u16_at(p.file, at + 0x48 + k * 2)? as i16) {
                *n = self.values(p, list, number)?;
            }
        }
        let new = self.copy(p.file, at)?;
        let n = self.list(OBJECTS, &name, new);
        self.put(new + 8, p.matrix);
        self.put(new + 0x3C, n as i32);
        self.names.push((new, new + 0x38, self.lists[OBJECTS][n].0.clone()));
        for (k, n) in numbers.iter().enumerate() {
            self.out[new + 0x48 + k * 2..][..2].copy_from_slice(&n.to_be_bytes());
        }
        self.known.insert(key, n);
        Some(n)
    }

    /// The lists of textures and palettes: for each name, which materials have it where.
    fn textures(&mut self) -> Option<()> {
        let mut of: [BTreeMap<String, Vec<(usize, usize)>>; 2] = Default::default();
        for (_, material) in &self.lists[MATERIALS] {
            for l in layers(self.out, *material)? {
                for (k, of) in of.iter_mut().enumerate() {
                    if let Some((.., name)) = self.names.iter().find(|(_, at, _)| *at == l + k * 4) {
                        of.entry(name.clone()).or_default().push((*material, l));
                    }
                }
            }
        }
        for (list, of) in [TEXTURES, PALETTES].into_iter().zip(of) {
            for (name, uses) in of {
                self.out.resize(self.out.len().next_multiple_of(4), 0);
                let at = self.out.len();
                self.out.extend((uses.len() as u32).to_be_bytes());
                for (material, layer) in uses {
                    self.out.extend(Self::way(at, material)?.to_be_bytes());
                    self.out.extend(Self::way(at, layer)?.to_be_bytes());
                }
                self.lists[list].push((name, at));
            }
        }
        Some(())
    }

    /// Writes `items` as a resource group.
    fn group(&mut self, items: &[(String, usize)]) -> Option<usize> {
        self.out.resize(self.out.len().next_multiple_of(4), 0);
        let at = self.out.len();
        let size = 8 + (items.len() + 1) * 16;
        self.out.resize(at + size, 0);
        self.put(at, size as i32);
        self.put(at + 4, items.len() as i32);
        let names: Vec<&[u8]> = items.iter().map(|(name, _)| name.as_bytes()).collect();
        for (n, node) in dict_tree(&names).into_iter().enumerate() {
            let e = at + 8 + n * 16;
            for (k, v) in [(0, node.id), (4, node.left), (6, node.right)] {
                self.out[e + k..e + k + 2].copy_from_slice(&v.to_be_bytes());
            }
            if let Some((name, item)) = n.checked_sub(1).map(|n| &items[n]) {
                let way = Self::way(at, *item)?;
                self.put(e + 12, way);
                self.names.push((at, e + 8, name.clone()));
            }
        }
        Some(at)
    }

    /// Writes the names, each once, and where each is.
    fn finish(mut self) -> Option<()> {
        let mut there: BTreeMap<String, usize> = BTreeMap::new();
        for (from, at, name) in std::mem::take(&mut self.names) {
            let to = *there.entry(name).or_insert_with_key(|name| {
                self.out.resize(self.out.len().next_multiple_of(4), 0);
                self.out.extend((name.len() as u32).to_be_bytes());
                let to = self.out.len();
                self.out.extend_from_slice(name.as_bytes());
                self.out.push(0);
                to
            });
            let way = Self::way(from, to)?;
            self.put(at, way);
        }
        self.out.resize(self.out.len().next_multiple_of(0x20), 0);
        // (The model goes on to the end of the file now.)
        let (size, whole) = (i32::try_from(self.out.len() - self.model).ok()?, i32::try_from(self.out.len()).ok()?);
        self.put(self.model + 4, size);
        self.put(8, whole);
        Some(())
    }
}

/// Has the MDL0 at `model` of the BRRES `out` draw `parts`, and nothing of its own. Its bones, and how it is put together,
/// stay as they are, byte for byte.
fn redraw(out: &mut Vec<u8>, model: usize, parts: &[Part]) -> Option<()> {
    if parts.is_empty() {
        for (name, at) in listed(out, model, 0)? {
            if name.starts_with("Draw") {
                *out.get_mut(at)? = 1;
            }
        }
        return Some(());
    }
    let stays: Vec<(String, usize)> = listed(out, model, 0)?.into_iter().filter(|(name, _)| !name.starts_with("Draw")).collect();
    // (Whether its parts are seen is up to the bone that says it of the stock ones.)
    let shown_by = draws(out, model)?.first()?.shown_by;
    // Whether what is drawn needs its normals, or its coordinates, turned with it.
    let needs = |b: &[u8], m: usize| Some([*b.get(m + 0x60)?, *b.get(m + 0x61)?]);
    let mut turned = needs(out, model)?;
    for p in parts {
        needs(p.file, p.model)?.iter().zip(&mut turned).for_each(|(a, b)| *b |= a);
    }
    out[model + 0x60..model + 0x62].copy_from_slice(&turned);
    let mut w = Writer { out, model, names: Vec::new(), lists: Default::default(), known: BTreeMap::new() };
    let mut commands: [Vec<u8>; 2] = Default::default();
    for p in parts {
        let (material, object) = (w.material(p)?, w.object(p)?);
        let list = &mut commands[usize::from(p.draw.late)];
        list.push(4);
        for n in [material, object, shown_by] {
            list.extend(u16::try_from(n).ok()?.to_be_bytes());
        }
        list.push(p.draw.order);
    }
    w.textures()?;
    w.lists[0] = stays;
    for (name, list) in ["DrawOpa", "DrawXlu"].into_iter().zip(commands).filter(|(_, list)| !list.is_empty()) {
        let at = w.out.len();
        w.out.extend(list);
        w.out.push(1);
        w.lists[0].push((name.to_owned(), at));
    }
    for list in (0..LISTS).filter(|list| *list != BONES) {
        let items = std::mem::take(&mut w.lists[list]);
        let way = if items.is_empty() { 0 } else { Writer::way(model, w.group(&items)?)? };
        w.put(model + 0x10 + list * 4, way);
    }
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{compare, fitted, MAX_STAGE};
    use crate::made_up::{board, collisions, entry, moving, simple, stage, swinging};

    const ROOM: (usize, usize) = (MAX_STAGE, usize::MAX);

    fn picture() -> Vec<u8> {
        ppo_brawl_assets::formats::brres::build_tex0(1, 32, 32, &[9; 32 * 32])
    }

    /// A stage whose platform is a board that swings on `name`'s bone in the file `at`, with its texture in the stage's own.
    fn swing(name: &str, at: i16, half: f32, far: f32) -> Vec<Entry> {
        let mut s = simple(60.0, 20.0, at, "Any");
        let texture = format!("{name}Wood");
        s[0].data = collisions(60.0, Some((name, "Plat"))).into();
        s[3].data = board(name, "Plat", half, &texture, far).into();
        s[5].data = build_brres(&[(&texture, picture()), ("Sky", picture())], &[]).into();
        s
    }

    /// The stage that is made of the two, before and after.
    fn made(skin: Vec<Entry>, stock: Vec<Entry>, room: (usize, usize)) -> (Archive, Option<Archive>) {
        let (skin, stock) = (stage(skin), stage(stock));
        let (a, b) = (Read::new(&skin).unwrap(), Read::new(&stock).unwrap());
        let m = compare(&a.outline, &b.outline, MAX_STAGE.into());
        assert!(m.fits(), "{:?}", m.findings);
        let (file, _) = fitted(&a, &b, &m);
        let read = |b: &[u8]| StageFile::read(b).unwrap().stage;
        (read(&file), with_own(&file, &stock, &skin, room).map(|b| read(&b)))
    }

    fn stock() -> Vec<Entry> {
        let mut s = swing("StgPlat", 80, 10.0, 38.0);
        s.push(entry(MODEL, 3, moving("StgBack", "TopN", (0.0, 0.0), 600)));
        s
    }

    fn model_of(a: &Archive) -> (Arc<[u8]>, usize) {
        let b = a.find((MODEL, 80)).unwrap().unpacked().unwrap();
        let at = models_of(&b).unwrap()[0];
        (b, at)
    }

    /// The points that the first thing it draws is of, and the textures it is drawn with.
    fn drawn(a: &Archive) -> (Vec<[f32; 3]>, Vec<String>) {
        let (b, model) = model_of(a);
        let draw = draws(&b, model).unwrap()[0];
        let object = listed(&b, model, OBJECTS).unwrap()[draw.object].1;
        let set = listed(&b, model, POINTS).unwrap()[usize::from(u16_at(&b, object + 0x48).unwrap())].1;
        let material = listed(&b, model, MATERIALS).unwrap()[draw.material].1;
        (points(&b, set).unwrap(), names_in(&b, material).unwrap())
    }

    #[test]
    fn a_skins_platform_is_drawn_on_the_stock_ones_bones() {
        // (A skin of Green Hill Zone or Smashville showed Project+'s own platform, bug report #1264.)
        let (before, after) = made(swing("StgOld", 3, 9.0, 50.0), stock(), ROOM);
        let after = after.unwrap();
        assert_eq!(drawn(&before).1, ["StgPlatWood"]);
        let (points, textures) = drawn(&after);
        assert_eq!((points[0], textures), ([-9.0, -2.0, 0.0], vec!["StgOldWood".to_owned()]));
        // What the game plays by are the stock file's own bytes: its bones, how they move, and how the model is put together.
        let ((was, model), (now, same)) = (model_of(&before), model_of(&after));
        assert_eq!(model, same);
        let bones = listed(&was, model, BONES).unwrap();
        assert_eq!(listed(&now, model, BONES).unwrap(), bones);
        assert_eq!(now[bones[0].1..][..0xD0], was[bones[0].1..][..0xD0]);
        assert_eq!(listed(&now, model, 0).unwrap()[0], listed(&was, model, 0).unwrap()[0]);
        let (a, b) = (Models::read(&was).unwrap(), Models::read(&now).unwrap());
        assert!(b.moves_as(&a, "StgPlat", "Plat") && a.moves_as(&b, "StgPlat", "Plat"));
        // The stock one's textures aren't needed any more.
        let count = |a: &Archive| a.entries.iter().filter(|e| e.kind == TEXTURE).count();
        assert_eq!((count(&before), count(&after)), (2, 1));
        // And all else is as it was.
        let others = |a: &Archive| a.entries.iter().filter(|e| e.kind != TEXTURE && e.key() != (MODEL, 80)).cloned().collect::<Vec<_>>();
        assert_eq!(others(&before), others(&after));
    }

    #[test]
    fn a_platforms_textures_come_along_from_its_models_file() {
        let mut skin = swing("StgOld", 3, 9.0, 50.0);
        skin[5].data = build_brres(&[("Sky", picture())], &[]).into();
        // (In the game's files, and here, the lists of a file can be anywhere in it.)
        let with = |file: &[u8]| {
            let mut out = file.to_vec();
            let textures = build_brres(&[("StgOldWood", picture())], &[]);
            let from = group(&textures, 0x18).unwrap()[0].1;
            let mut folders = group(file, 0x18).unwrap();
            let base = out.len().next_multiple_of(0x20);
            out.resize(base, 0);
            out.extend(textures);
            folders.push(("Textures(NW4R)".into(), base + from));
            let root = out.len().next_multiple_of(0x20);
            out.resize(root + 8 + 8 + (folders.len() + 1) * 16, 0);
            out[0x0C..0x0E].copy_from_slice(&(root as u16).to_be_bytes());
            out[root + 12..root + 16].copy_from_slice(&(folders.len() as u32).to_be_bytes());
            for (n, (name, at)) in folders.iter().enumerate() {
                let e = root + 16 + (n + 1) * 16;
                let text = out.len() - (root + 8);
                out.extend(name.as_bytes());
                out.push(0);
                out[e + 8..e + 12].copy_from_slice(&(text as u32).to_be_bytes());
                out[e + 12..e + 16].copy_from_slice(&((*at as i64 - (root + 8) as i64) as i32).to_be_bytes());
            }
            out
        };
        skin[3].data = with(&skin[3].data).into();
        let (_, after) = made(skin, stock(), ROOM);
        let after = after.unwrap();
        let brought: Vec<_> = after.entries.iter().filter(|e| e.kind == TEXTURE && e.index > 0).collect();
        assert_eq!(brought.len(), 1);
        assert_eq!(sizes(&brought[0].data).unwrap()[0].0, "StgOldWood");
    }

    #[test]
    fn the_stock_platform_stays_where_the_skins_cannot_be_taken_over() {
        // Nothing that one could stand on is drawn there.
        assert!(made(swing("StgOld", 3, 2.0, 50.0), stock(), ROOM).1.is_none());
        let mut skin = swing("StgOld", 3, 9.0, 50.0);
        skin[3].data = swinging(&moving("StgOld", "Plat", (0.0, 0.0), 600), 50.0).into();
        assert!(made(skin, stock(), ROOM).1.is_none());
        // There is no room for it.
        let (before, after) = made(swing("StgOld", 3, 9.0, 50.0), stock(), ROOM);
        let size = after.unwrap().write().len();
        assert!(size < before.write().len());
        assert!(made(swing("StgOld", 3, 9.0, 50.0), stock(), (size, usize::MAX)).1.is_some());
        assert!(made(swing("StgOld", 3, 9.0, 50.0), stock(), (size - 1, usize::MAX)).1.is_none());
        // And a skin whose platform is the stock one's in every way has nothing to be changed.
        assert!(made(swing("StgPlat", 80, 9.0, 38.0), stock(), ROOM).1.is_none());
    }

    #[test]
    fn a_platform_of_another_size_lies_as_it_did() {
        let on: Place = [[0.0, 2.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 2.0], [10.0, 0.0, 0.0]];
        let of: Place = [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [10.0, 4.0, 6.0]];
        let shift = within(&of, &on).unwrap();
        assert_eq!(shift, Shift { times: [0.5; 3], on: [2.0, 0.0, 3.0] });
        let p = [3.0, -4.0, 5.0];
        assert_eq!(put(&on, shift.of(p)), put(&of, p));
        let level: Place = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];
        assert!(within(&level, &on).is_none());
    }
}
