//! Whether a stage skin can take a stock stage's place, and the file that puts it there.
//!
//! A game is only the same on both machines when both stages play the same: so a skin that is to play online gives
//! what is *seen* (its models, textures and scenes) and the stock file everything the game *plays by* (collisions,
//! positions, camera and blast zones, items, the module's data). That works when the skin was made over the same
//! layout: its own collisions lie where the stock ones do.

use crate::collision::{self, Binding, Collisions, Line};
use crate::model::{mended, names_hold, Models};
use crate::pac::{Archive, Entry, StageFile, MODEL, SCENE, TEXTURE};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The room for a stage's ARC in the game's heap (`StageResoruce`) when the layout asks for none beside it. (Past it
/// the file is written over what comes next, and the game never gets into the match.)
pub const MAX_STAGE: usize = 0x66_0000;
/// What a layout gives a stage's file, and what its code does with it (as seen in the game).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// The room for the stage's ARC.
    pub room: usize,
    /// And for its models once they are shown ([`Models::built`]), in a heap of their own.
    pub shown: usize,
    /// The model file whose animations it waits for: the next random number is drawn when one ends.
    pub waits_for: Option<i16>,
    /// It never looks for the bones of its models. (Where it does, it draws other random numbers without them.)
    pub blind: bool,
    /// The model files, first to last, that are characters to it: it draws random numbers for each that has a body.
    pub cast: Option<(i16, i16)>,
}

impl From<usize> for Place {
    fn from(room: usize) -> Place {
        Place { room, shown: usize::MAX, waits_for: None, blind: true, cast: None }
    }
}

/// Models from this index up are positions (spawns, camera, items), not seen.
const POSITIONS: i16 = 100;
/// But for this one: where the Pokémon Trainer stands, and all of it is drawn. Many stages have more of their looks there.
/// (A few have more positions.)
const TRAINER: i16 = 101;
/// How far a skin's collisions may be from the stock ones (a tenth of a fighter's height).
pub const NEAR: f32 = 2.0;

/// What keeps a skin from a stage, or from playing online there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Finding {
    /// Its collisions are another layout's.
    OtherLayout,
    /// A platform that moves in the stock stage moves otherwise.
    OtherMoves,
    /// It has models that the stage's code would never show.
    HiddenModels,
    /// Larger than the game has room for.
    TooLarge,
    /// The game would hang on one of its models.
    Broken,
}

/// One seen model file of a stage.
pub struct Seen {
    pub index: i16,
    pub models: Models,
}

/// One entry of a stage's ARC, by what the game's heap needs for it.
struct Part {
    kind: i16,
    index: i16,
    size: usize,
    built: usize,
    is_seen: bool,
}

/// What a stage is compared by.
pub struct Outline {
    parts: Vec<Part>,
    collisions: Collisions,
    seen: Vec<Seen>,
    /// The game would hang on one of its models.
    pub broken: bool,
    /// Its collisions at rest.
    lines: Vec<Line>,
}

/// A stage's file, read.
pub struct Read {
    file: StageFile,
    pub outline: Outline,
    /// A model of it had to be mended.
    mended: bool,
}

/// `real`: the entry `e` stands for, or itself.
fn is_seen(e: &Entry, real: &Entry) -> bool {
    let places = || real.unpacked().and_then(|b| Models::read(&b)).is_none_or(|m| m.are_positions());
    e.kind == MODEL && (e.index < POSITIONS || (e.index == TRAINER && !places()))
}

impl Outline {
    fn new(stage: &Archive) -> Outline {
        let size = |e: &Entry| (0x20 + e.data.len()).next_multiple_of(0x20);
        // (One that stands for another takes no room of its own.)
        let part = |e: &Entry| Part { kind: e.kind, index: e.index, size: size(e), built: 0, is_seen: stage.resolve(e).is_some_and(|real| is_seen(e, real)) };
        let mut parts: Vec<Part> = stage.entries.iter().map(part).collect();
        let are_seen = || stage.entries.iter().zip(&parts).filter(|(_, p)| p.is_seen).map(|(e, _)| e);
        let one = |e: &Entry| Some(Seen { index: e.index, models: Models::read(&stage.resolve(e)?.unpacked()?)? });
        let seen: Vec<Seen> = are_seen().filter_map(one).collect();
        let mut collisions = collision::read(stage);
        let lines = collisions.at_rest(|b, p| seen.iter().find_map(|s| s.models.place(&b.model, &b.bone, p)));
        let moves = |b: &Binding| seen.iter().any(|s| s.models.has_bone(&b.model, &b.bone) && !s.models.stands(&b.model, &b.bone));
        let (moving, still) = std::mem::take(&mut collisions.loose).into_iter().partition(moves);
        collisions.loose = still;
        let moving: Vec<Binding> = moving;
        for b in moving {
            if !collisions.bound.contains(&b) {
                collisions.bound.push(b);
            }
        }
        let broken = are_seen().filter(|e| !e.data.is_empty()).any(|e| e.unpacked().is_none_or(|b| !names_hold(&b)));
        for p in parts.iter_mut().filter(|p| p.is_seen) {
            p.built = seen.iter().find(|s| s.index == p.index).map_or(0, |s| s.models.built);
        }
        Outline { parts, collisions, seen, broken, lines }
    }

    /// Only what a skin is compared with.
    pub fn small(mut self) -> Outline {
        for s in &mut self.seen {
            s.models.keep(self.collisions.bound.iter().chain(&self.collisions.loose).map(|b| (b.model.as_str(), b.bone.as_str())));
        }
        self
    }

    /// About how many bytes the game takes to show its models, besides the file.
    pub fn built(&self) -> usize {
        self.parts.iter().map(|p| p.built).sum()
    }

    fn at(&self, index: i16) -> Option<&Seen> {
        self.seen.iter().find(|s| s.index == index)
    }

    /// The bones its moving platforms hang on, with the model file each is in.
    fn bound(&self) -> impl Iterator<Item = (&Binding, &Seen)> {
        self.collisions.bound.iter().flat_map(|b| self.seen.iter().filter(|s| s.models.has_bone(&b.model, &b.bone)).map(move |s| (b, s)))
    }

    /// Those of the file `index`.
    fn on(&self, index: i16) -> impl Iterator<Item = (&Binding, &Seen)> {
        self.bound().filter(move |(_, s)| s.index == index)
    }

    /// Its platforms hang on a model of the file `index`.
    fn moves(&self, index: i16) -> bool {
        self.on(index).next().is_some()
    }

    /// Whether `skin`, without a model for a platform of this stage's file `index`, needs this one to be seen: the
    /// platform goes about, and the skin has none of its own that does in another file (older versions of a layout have
    /// them there).
    fn shown(&self, index: i16, skin: &Outline) -> bool {
        let own = skin.bound().filter(|(_, s)| s.models.draws).count();
        own < self.collisions.bound.len() && self.on(index).any(|(b, s)| !s.models.stands(&b.model, &b.bone))
    }

    /// It has something to stand on, and something to see.
    pub fn is_stage(&self) -> bool {
        self.lines.iter().any(|l| l.floor) && self.seen.iter().any(|s| s.models.draws)
    }
}

impl Read {
    pub fn new(bytes: &[u8]) -> Option<Read> {
        let mut file = StageFile::read(bytes)?;
        let mut mends = false;
        for e in file.stage.entries.iter_mut().filter(|e| !e.data.is_empty() && is_seen(e, e)) {
            if let Some(b) = e.unpacked().and_then(|b| mended(&b)) {
                e.data = b.into();
                mends = true;
            }
        }
        let outline = Outline::new(&file.stage);
        Some(Read { file, outline, mended: mends })
    }

    /// The file as it came, when the game takes it so, or mended and packed.
    pub fn whole(&self, bytes: &[u8]) -> Vec<u8> {
        if self.mended || !self.file.is_packed {
            self.file.with(&self.file.stage, None)
        } else {
            bytes.to_vec()
        }
    }

    /// It has something at `key`.
    pub fn holds(&self, key: (i16, i16)) -> bool {
        self.file.stage.find(key).is_some()
    }

    /// The stage's ARC, unpacked: what takes the game's stage heap.
    pub fn size(&self) -> usize {
        self.file.unpacked
    }

    /// The bytes of the model file `index`.
    fn model(&self, index: i16) -> Option<Arc<[u8]>> {
        self.file.stage.find((MODEL, index))?.unpacked()
    }
}

/// How `skin` lies over `stock`.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub distance: f32,
    pub findings: Vec<Finding>,
    /// The skin's models the stage's code wouldn't show, with the index each can take.
    moved: Vec<(i16, i16)>,
    /// The model files of the stock stage whose platforms stand still, where the skin has something else: the skin draws
    /// its own platforms, and that file of its is among `moved`.
    aside: Vec<i16>,
    /// Where the skin has an empty model for one of the stock stage, its own goes there ([`Place::blind`]).
    slim: bool,
    /// There is no room for the textures of the stock platforms.
    bare: bool,
    waits_for: Option<i16>,
    /// The skin's characters where the stock stage has none, or others: they stay out.
    out: Vec<i16>,
}

impl Match {
    pub fn fits(&self) -> bool {
        self.findings.is_empty()
    }
}

pub fn compare(skin: &Outline, stock: &Outline, place: Place) -> Match {
    // A platform's model can be in another file than the stock one's (older versions of the layout numbered them otherwise).
    let mut moved: Vec<(i16, i16)> = Vec::new();
    for (b, s) in stock.bound().filter(|(_, s)| skin.at(s.index).is_none_or(|own| !own.models.draws)) {
        let is = |own: &&Seen| own.models.draws && own.models.has(&b.model) && stock.at(own.index).is_none() && own.models.moves_as(&s.models, &b.model, &b.bone);
        if let Some(own) = skin.seen.iter().find(is).filter(|own| !moved.iter().any(|(from, to)| *from == own.index || *to == s.index)) {
            moved.push((own.index, s.index));
        }
    }
    // (A platform that stands still can as well be drawn by another model.)
    let draws_its_own = |own: &&Seen| own.models.draws && stock.moves(own.index) && stock.on(own.index).all(|(b, s)| s.models.stands(&b.model, &b.bone) && !own.models.has(&b.model));
    let aside: Vec<i16> = skin.seen.iter().filter(|own| !moved.iter().any(|(from, to)| *from == own.index || *to == own.index)).filter(draws_its_own).map(|s| s.index).collect();
    let put = |at: i16| moved.iter().find(|(_, to)| *to == at).and_then(|(from, _)| skin.at(*from)).or_else(|| skin.at(at));
    // (A platform the skin has nothing for stays the stock one.)
    let same = |(b, s): (&Binding, &Seen)| aside.contains(&s.index) || put(s.index).is_none_or(|own| !own.models.draws || own.models.moves_as(&s.models, &b.model, &b.bone));
    // (The skin's platforms are put where the stock ones stand.)
    let own = skin.collisions.at_rest(|b, p| {
        let theirs = stock.bound().find(|(s, _)| *s == b).filter(|of| same(*of));
        theirs.map_or_else(|| skin.seen.iter().find_map(|s| s.models.place(&b.model, &b.bone, p)), |(_, s)| s.models.place(&b.model, &b.bone, p))
    });
    let distance = collision::distance(&own, &stock.lines, 200.0);
    let mut findings = Vec::new();
    if distance > NEAR {
        findings.push(Finding::OtherLayout);
    }
    // (Ground can hang on a bone the stock stage doesn't have, and lies where it is written. The skin's own would take it along.)
    let has = |s: &Seen, b: &Binding| s.models.has_bone(&b.model, &b.bone);
    let astray = stock.collisions.bound.iter().filter(|b| !stock.seen.iter().any(|s| has(s, b))).any(|b| skin.seen.iter().any(|s| s.models.draws && has(s, b) && !s.models.does_nothing(&b.model, &b.bone)));
    // (Nor may ground move that stands still in the stock stage.)
    let astray = astray || stock.collisions.loose.iter().any(|b| skin.seen.iter().any(|s| s.models.draws && has(s, b) && !s.models.stands(&b.model, &b.bone)));
    let in_time = |i: i16| stock.at(i).zip(put(i)).is_none_or(|(s, own)| !own.models.draws || own.models.times_as(&s.models));
    if !stock.bound().all(same) || astray || !place.waits_for.is_none_or(in_time) {
        findings.push(Finding::OtherMoves);
    }
    let is_cast = |i: i16| place.cast.is_some_and(|(first, last)| (first..=last).contains(&i));
    let out: Vec<i16> = skin.seen.iter().filter(|s| is_cast(s.index) && s.models.draws && stock.at(s.index).is_none_or(|t| t.models.cast != s.models.cast)).map(|s| s.index).collect();
    let mut free: Vec<i16> = stock.seen.iter().filter(|s| !is_cast(s.index) && s.models.draws && !stock.moves(s.index) && skin.at(s.index).is_none_or(|own| !own.models.draws)).map(|s| s.index).collect();
    // (The trainer's place last, as most stages have nothing to see there.)
    let trainer = |s: &Seen| s.index == TRAINER && !s.models.draws && skin.at(TRAINER).is_none_or(|own| !own.models.draws);
    free.extend(stock.seen.iter().filter(|s| trainer(s)).map(|s| s.index));
    free.sort_unstable_by(|a, b| b.cmp(a));
    let hidden: Vec<i16> = skin.seen.iter().filter(|s| s.models.draws && !out.contains(&s.index) && (stock.at(s.index).is_none() || aside.contains(&s.index)) && !moved.iter().any(|(from, _)| *from == s.index)).map(|s| s.index).collect();
    for from in hidden {
        match free.pop() {
            Some(to) => moved.push((from, to)),
            None => {
                findings.push(Finding::HiddenModels);
                break;
            }
        }
    }
    let mut out = Match { distance, findings, moved, aside, slim: place.blind, bare: false, waits_for: place.waits_for, out };
    if out.fits() {
        let too_large = |m: &Match| size(skin, stock, m) > place.room || built(skin, stock, m) > place.shown;
        out.bare = too_large(&out);
        if too_large(&out) {
            out.findings.push(Finding::TooLarge);
        }
    }
    out
}

/// What of a stage's file stands at a place of its ARC, in the stock stage with the skin's looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// Nothing: the other file's goes there.
    No,
    /// It, at this index.
    At(i16),
    /// It, with nothing of it seen.
    Blank,
}

/// What is taken of the stock stage's entry `p`: what the game plays by, and what the skin has nothing for. A model
/// file of the skin's with nothing to see in it is as good as none: the stage's code looks for the bones of its own
/// (and draws other random numbers without them).
fn of_stock(p: &Part, skin: &Outline, stock: &Outline, by: &Match) -> Taken {
    if p.is_seen {
        if by.aside.contains(&p.index) {
            return Taken::Blank;
        }
        let own = skin.at(p.index).filter(|_| !by.out.contains(&p.index));
        if by.moved.iter().any(|(_, to)| *to == p.index) || own.is_some_and(|own| own.models.draws) {
            return Taken::No;
        }
        // (The stock stage's own looks are not the skin's: only its moving platforms are drawn.)
        return match stock.at(p.index).is_some_and(|s| s.models.draws) && !stock.shown(p.index, skin) {
            true if by.slim && own.is_some() && !stock.moves(p.index) => Taken::No,
            true => Taken::Blank,
            false => Taken::At(p.index),
        };
    }
    let has_scene = || skin.parts.iter().any(|p| p.kind == SCENE);
    if p.kind == TEXTURE {
        // (Of the platforms that are drawn as they are.)
        let own = |i: i16| by.moved.iter().any(|(_, to)| *to == i) || skin.at(i).is_some_and(|s| s.models.draws);
        let shown = !by.bare && stock.seen.iter().any(|s| s.models.draws && stock.shown(s.index, skin) && !own(s.index));
        let after = skin.parts.iter().filter(|p| p.kind == TEXTURE).map(|p| p.index + 1).max().unwrap_or(0);
        return if shown { Taken::At(after + p.index) } else { Taken::No };
    }
    if p.kind == SCENE && has_scene() {
        return Taken::No;
    }
    Taken::At(p.index)
}

/// What is taken of the skin's entry `p`: its models, where the stage shows them, its textures and scenes.
fn of_skin(p: &Part, skin: &Outline, stock: &Outline, by: &Match) -> Taken {
    if !p.is_seen {
        return if matches!(p.kind, TEXTURE | SCENE) { Taken::At(p.index) } else { Taken::No };
    }
    let Some(own) = skin.at(p.index).filter(|_| !by.out.contains(&p.index)) else { return Taken::No };
    if let Some((_, to)) = by.moved.iter().find(|(from, _)| *from == p.index) {
        return Taken::At(*to);
    }
    if by.moved.iter().any(|(_, to)| *to == p.index) {
        return Taken::No;
    }
    let there = stock.at(p.index).is_some_and(|s| own.models.draws || (by.slim && s.models.draws && !stock.moves(p.index)));
    if there { Taken::At(p.index) } else { Taken::No }
}

/// What the stock stage with the skin's looks is of.
fn parts<'a>(skin: &'a Outline, stock: &'a Outline, by: &'a Match) -> impl Iterator<Item = &'a Part> {
    let theirs = stock.parts.iter().filter(|p| of_stock(p, skin, stock, by) != Taken::No);
    theirs.chain(skin.parts.iter().filter(|p| of_skin(p, skin, stock, by) != Taken::No))
}

/// How much of the game's heap for a stage's file it needs.
fn size(skin: &Outline, stock: &Outline, by: &Match) -> usize {
    0x40 + parts(skin, stock, by).map(|p| p.size).sum::<usize>()
}

/// And of the one its models are shown from.
fn built(skin: &Outline, stock: &Outline, by: &Match) -> usize {
    parts(skin, stock, by).map(|p| p.built).sum()
}

/// The stock stage with the skin's looks, and its size unpacked.
pub fn fitted(skin: &Read, stock: &Read, by: &Match) -> (Vec<u8>, usize) {
    let (own, theirs) = (&skin.file.stage, &stock.file.stage);
    let (file, stock_file) = (skin, stock);
    let (skin, stock) = (&skin.outline, &stock.outline);
    let mut entries: Vec<Entry> = Vec::new();
    for (e, p) in theirs.entries.iter().zip(&stock.parts) {
        let (taken, Some(real)) = (of_stock(p, skin, stock, by), theirs.resolve(e)) else { continue };
        let data = match taken {
            Taken::No => continue,
            Taken::At(at) => {
                entries.push(Entry { index: at, data: real.data.clone(), redirect: -1, ..e.clone() });
                continue;
            }
            Taken::Blank => {
                let mut blank = stock_file.model(e.index).map_or_else(|| real.data.to_vec(), |b| b.to_vec());
                ppo_skins::thumbnails::blank_models(&mut blank);
                blank.into()
            }
        };
        entries.push(Entry { data, redirect: -1, ..e.clone() });
    }
    for (e, p) in own.entries.iter().zip(&skin.parts) {
        let (Taken::At(index), Some(real)) = (of_skin(p, skin, stock, by), own.resolve(e)) else { continue };
        let mut data = real.data.clone();
        if let Some(s) = skin.at(e.index).filter(|_| p.is_seen) {
            let bound: Vec<_> = stock.bound().filter(|(_, t)| t.index == index).collect();
            let timed = stock.at(index).filter(|_| by.waits_for == Some(index));
            if let (true, Some(was), Some(theirs)) = (!bound.is_empty() || timed.is_some(), file.model(e.index), stock_file.model(index)) {
                let mut placed = was.to_vec();
                for (b, t) in bound {
                    s.models.stand_as(&t.models, &b.model, &b.bone, &mut placed, &theirs);
                }
                if let Some(t) = timed {
                    s.models.end_as(&t.models, &mut placed);
                }
                if placed[..] != was[..] {
                    data = placed.into();
                }
            }
        }
        entries.push(Entry { index, data, redirect: -1, ..e.clone() });
    }
    // An entry like one before it stands for that one again.
    for at in 1..entries.len() {
        let (before, rest) = entries.split_at_mut(at);
        let e = &mut rest[0];
        if !e.data.is_empty() && is_seen(e, e) {
            if let Some(real) = before.iter().position(|b| b.kind == MODEL && b.data == e.data) {
                (e.data, e.redirect) = (Vec::new().into(), real as i16);
            }
        }
    }
    let mut stage = theirs.clone();
    stage.entries = entries;
    let size = stage.write().len();
    (stock_file.file.with(&stage, file.file.effects()), size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{collisions, entry, keyed, loose, misnamed, model, moving, simple, stage, twin, DRAW_LIST, forest, with_faces};
    use crate::pac::MISC;

    fn read(entries: Vec<Entry>) -> Read {
        Read::new(&stage(entries)).unwrap()
    }

    fn findings(skin: Vec<Entry>, stock: Vec<Entry>) -> Vec<Finding> {
        compare(&read(skin).outline, &read(stock).outline, MAX_STAGE.into()).findings
    }

    /// The skin put on the stock stage.
    fn made(skin: Vec<Entry>, stock: Vec<Entry>) -> Archive {
        let (skin, stock) = (read(skin), read(stock));
        let m = compare(&skin.outline, &stock.outline, MAX_STAGE.into());
        assert_eq!(m.findings, []);
        StageFile::read(&fitted(&skin, &stock, &m).0).unwrap().stage
    }

    fn drawn(b: &[u8]) -> bool {
        b.windows(DRAW_LIST.len()).any(|w| w == DRAW_LIST)
    }

    fn data(a: &Archive, kind: i16, index: i16) -> Arc<[u8]> {
        a.find((kind, index)).unwrap().unpacked().unwrap()
    }

    #[test]
    fn a_skin_over_the_same_layout_gives_its_looks_and_the_stock_stage_all_else() {
        let (skin, stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        let out = made(skin.clone(), stock.clone());
        assert_eq!(data(&out, MODEL, 1), skin[2].data);
        assert_eq!((&*data(&out, TEXTURE, 0), &*data(&out, SCENE, 0)), (&b"Mine"[..], &b"Mine"[..]));
        for e in stock.iter().filter(|e| e.kind == MISC || e.index >= POSITIONS) {
            assert_eq!(data(&out, e.kind, e.index), e.data);
        }
    }

    #[test]
    fn another_ground_is_another_layout() {
        assert_eq!(findings(simple(61.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock")), []);
        assert_eq!(findings(simple(66.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock")), [Finding::OtherLayout]);
    }

    #[test]
    fn a_platform_that_only_stands_elsewhere_at_rest_is_put_where_the_stock_one_is() {
        let out = made(simple(60.0, 35.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        let platform = Models::read(&data(&out, MODEL, 2)).unwrap();
        assert_eq!(platform.place("StgPlat", "PlatM", (0.0, 0.0)), Some((0.0, 20.0)));
    }

    #[test]
    fn a_platform_that_stands_still_can_be_drawn_by_any_model_of_the_skins() {
        let still = |looks: &str| {
            let mut s = simple(60.0, 20.0, 2, looks);
            s[3].data = model("StgPlat", "PlatM", (0.0, 20.0), true).into();
            s
        };
        let mut skin = still("Mine");
        // Its own platform hangs on another model, in the place of the stock one's.
        skin[0].data = collisions(60.0, Some(("StgOwn", "TopN"))).into();
        skin[3].data = model("StgOwn", "TopN", (0.0, 20.0), true).into();
        assert_eq!(findings(skin.clone(), still("Stock")), [Finding::HiddenModels]);
        let mut stock = still("Stock");
        stock.push(entry(MODEL, 5, model("StgBack", "TopN", (0.0, 0.0), true)));
        let out = made(skin.clone(), stock.clone());
        assert_eq!(data(&out, MODEL, 5), skin[3].data);
        let there = Models::read(&data(&out, MODEL, 2)).unwrap();
        assert!(there.has("StgPlat") && !drawn(&data(&out, MODEL, 2)));
        // Without any, the stock one isn't seen either.
        let mut none = still("Mine");
        none.remove(3);
        assert!(!drawn(&data(&made(none, stock.clone()), MODEL, 2)));
    }

    #[test]
    fn a_skins_own_platform_in_another_file_is_the_one_that_is_seen() {
        let (mut skin, stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 80, "Stock"));
        // The platform hangs on the main model, as it once did in the stock stage.
        skin[0].data = collisions(60.0, Some(("StgMine", "Plat"))).into();
        skin[2].data = moving("StgMine", "Plat", (0.0, 20.0), 599).into();
        skin.remove(3);
        let out = made(skin, stock);
        assert!(drawn(&data(&out, MODEL, 1)) && !drawn(&data(&out, MODEL, 80)));
        assert!(out.find((TEXTURE, 1)).is_none());
    }

    #[test]
    fn a_platforms_animation_can_have_another_name() {
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        let was = skin[3].data.to_vec();
        // (The model's name comes first, then its animation's.)
        let at = was.windows(8).rposition(|w| w == b"StgPlat\0").unwrap();
        let mut b = was;
        b[at..at + 7].copy_from_slice(b"Another");
        skin[3].data = b.into();
        assert_eq!(findings(skin, simple(60.0, 20.0, 2, "Stock")), []);
    }

    #[test]
    fn a_platform_moves_by_the_stock_numbers_to_the_last_bit() {
        let (mut skin, mut stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        let pace = 1.0f32 / 3600.0;
        stock[3].data = keyed(&stock[3].data, pace).into();
        skin[3].data = keyed(&skin[3].data, f32::from_bits(pace.to_bits() + 1)).into();
        assert!(skin[3].data != stock[3].data);
        assert_eq!(data(&made(skin, stock.clone()), MODEL, 2), stock[3].data);
    }

    #[test]
    fn a_character_the_stock_stage_lacks_stays_out() {
        let with = |looks: &str, bone: &str, drawn: bool| [simple(60.0, 20.0, 2, looks), vec![entry(MODEL, 31, model(looks, bone, (0.0, 0.0), drawn))]].concat();
        let put = |skin: Vec<Entry>, stock: Vec<Entry>| {
            let (skin, stock) = (read(skin), read(stock));
            let m = compare(&skin.outline, &stock.outline.small(), Place { cast: Some((31, 67)), ..MAX_STAGE.into() });
            assert_eq!(m.findings, []);
            m.out
        };
        assert_eq!(put(with("Mine", "Lfoot1", true), with("Stock", "TopN", false)), [31]);
        assert_eq!(put(with("Mine", "Lfoot1", true), with("Stock", "Lfoot1", true)), [0i16; 0]);
        let (skin, stock) = (read(with("Mine", "Lfoot1", true)), read(with("Stock", "TopN", false)));
        let m = compare(&skin.outline, &stock.outline, Place { cast: Some((31, 67)), ..MAX_STAGE.into() });
        let made = StageFile::read(&fitted(&skin, &stock, &m).0).unwrap().stage;
        assert_eq!(data(&made, MODEL, 31), with("Stock", "TopN", false)[7].data);
    }

    #[test]
    fn animations_the_stage_waits_for_end_where_the_stock_ones_do() {
        let tree = |looks: &str, name: &str, frames: u16, round: bool| {
            let mut s = simple(60.0, 20.0, 2, looks);
            let mut b = moving(name, "Eyes", (0.0, 0.0), frames);
            // (After the length: whether it goes round.)
            let at = b.windows(4).rposition(|w| w[..2] == frames.to_be_bytes() && w[2..] == [0, 0]).unwrap();
            b[at + 7] = u8::from(round);
            s.push(entry(MODEL, 5, b));
            s
        };
        let place = Place { waits_for: Some(5), ..MAX_STAGE.into() };
        let on = |skin: Vec<Entry>| {
            let (skin, stock) = (read(skin), read(tree("Stock", "Whispy", 100, false)));
            let m = compare(&skin.outline, &stock.outline, place);
            (m.findings.clone(), m.fits().then(|| data(&StageFile::read(&fitted(&skin, &stock, &m).0).unwrap().stage, MODEL, 5)))
        };
        assert_eq!(on(tree("Mine", "KingBoo", 100, true)), (vec![], Some(tree("Mine", "KingBoo", 100, false)[7].data.clone())));
        assert_eq!(on(tree("Mine", "KingBoo", 90, false)).0, [Finding::OtherMoves]);
        // (Without a tree the stock one stays, unseen.)
        assert_eq!(on(simple(60.0, 20.0, 2, "Mine")).0, []);
        let mut face = simple(60.0, 20.0, 2, "Mine");
        face.push(entry(MODEL, 5, with_faces("KingBoo", "Eyes", 100, &["All"])));
        assert_eq!(on(face).0, [Finding::OtherMoves]);
    }

    #[test]
    fn ground_that_hangs_on_no_bone_of_the_stock_stage_stays_off_the_skins() {
        let mut stock = simple(60.0, 20.0, 2, "Stock");
        stock[0].data = collisions(60.0, Some(("StgGone", "PlatM"))).into();
        let with = |place: (f32, f32)| {
            let mut skin = simple(60.0, 20.0, 2, "Mine");
            skin[0].data = collisions(60.0, None).into();
            skin[2].data = model("StgGone", "PlatM", place, true).into();
            skin
        };
        assert_eq!(findings(with((0.0, 0.0)), stock.clone()), []);
        assert_eq!(findings(with((0.0, 0.4)), stock), [Finding::OtherMoves]);
    }

    #[test]
    fn ground_with_points_of_its_own_moves_with_its_bone_too() {
        let loose = |looks: &str, data: Vec<u8>| {
            let mut s = simple(60.0, 20.0, 2, looks);
            let mut ground = collisions(60.0, Some(("StgPlat", "PlatM")));
            let last = ground.len() - 0x6C;
            ground[last + 0x11] = 2;
            s[0].data = ground.into();
            s[3].data = data.into();
            s
        };
        let still = || model("StgPlat", "PlatM", (0.0, 20.0), true);
        let going = |frames: u16| moving("StgPlat", "PlatM", (0.0, 20.0), frames);
        assert_eq!(findings(loose("Mine", going(600)), loose("Stock", going(600))), []);
        assert_eq!(findings(loose("Mine", going(500)), loose("Stock", going(600))), [Finding::OtherMoves]);
        assert_eq!(findings(loose("Mine", going(600)), loose("Stock", still())), [Finding::OtherMoves]);
        assert_eq!(findings(loose("Mine", still()), loose("Stock", still())), []);
    }

    #[test]
    fn a_platform_that_moves_otherwise_is_no_skin_of_the_stage() {
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        skin[3].data = moving("StgPlat", "PlatM", (0.0, 20.0), 500).into();
        assert_eq!(findings(skin, simple(60.0, 20.0, 2, "Stock")), [Finding::OtherMoves]);
    }

    #[test]
    fn a_second_bone_of_a_name_is_not_taken_for_the_first() {
        let mut twice = simple(60.0, 20.0, 2, "Stock");
        twice[3].data = twin(&model("StgPlat", "PlatM", (0.0, 20.0), true), "PlatM").into();
        let own = Read::new(&stage(twice.clone())).unwrap();
        assert_eq!(own.outline.lines.iter().map(|l| l.from.1).collect::<Vec<_>>(), [0.0, 20.0]);
        let known = Read::new(&stage(twice)).unwrap().outline.small();
        assert_eq!(compare(&own.outline, &known, MAX_STAGE.into()).findings, []);
    }

    #[test]
    fn a_platform_in_another_file_than_the_stock_one_takes_its_place() {
        let (skin, stock) = (simple(60.0, 20.0, 4, "Mine"), simple(60.0, 20.0, 80, "Stock"));
        let out = made(skin.clone(), stock);
        assert_eq!(data(&out, MODEL, 80), skin[3].data);
        assert!(out.find((MODEL, 4)).is_none());
    }

    #[test]
    fn a_model_the_stage_never_shows_takes_a_free_place_or_is_a_finding() {
        let extra = || entry(MODEL, 9, model("StgExtra", "TopN", (0.0, 0.0), true));
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        skin.push(extra());
        let mut stock = simple(60.0, 20.0, 2, "Stock");
        assert_eq!(findings(skin.clone(), stock.clone()), [Finding::HiddenModels]);
        stock.push(entry(MODEL, 5, model("StgBack", "TopN", (0.0, 0.0), true)));
        assert_eq!(data(&made(skin, stock), MODEL, 5), extra().data);
    }

    #[test]
    fn the_trainers_place_is_seen_where_it_holds_no_positions() {
        let looks = |name: &str| entry(MODEL, TRAINER, model(name, "TopN", (0.0, 0.0), true));
        let trainer = || entry(MODEL, TRAINER, model("PokeTrainer00", "PokeTrainer00", (0.0, 0.0), false));
        let places = || entry(MODEL, TRAINER, model("stagePosition_Denki", "Player1", (0.0, 0.0), false));
        let with = |looks: &str, more: Entry| [simple(60.0, 20.0, 2, looks), vec![more]].concat();
        // All its looks can be there.
        let mut skin = with("Mine", looks("StgMine"));
        skin[2].data = model("static", "Static", (0.0, 0.0), false).into();
        assert!(read(skin.clone()).outline.is_stage());
        assert_eq!(data(&made(skin.clone(), with("Stock", trainer())), MODEL, TRAINER), skin[7].data);
        // (With positions there in the stock stage, they take the place of what the skin has nothing for.)
        assert_eq!(data(&made(skin.clone(), with("Stock", places())), MODEL, 1), skin[7].data);
        assert_eq!(findings(with("Mine", looks("StgMore")), with("Stock", places())), [Finding::HiddenModels]);
        // What the stage wouldn't show has room there, unless the skin has looks of its own there.
        let hidden = || entry(MODEL, 9, model("StgExtra", "TopN", (0.0, 0.0), true));
        let mut skin = with("Mine", hidden());
        assert_eq!(data(&made(skin.clone(), with("Stock", trainer())), MODEL, TRAINER), hidden().data);
        skin.push(looks("StgMore"));
        assert_eq!(findings(skin, with("Stock", trainer())), [Finding::HiddenModels]);
        // A skin without any leaves the stock one there, not seen.
        assert_eq!(data(&made(simple(60.0, 20.0, 2, "Mine"), with("Stock", trainer())), MODEL, TRAINER), trainer().data);
        assert!(!drawn(&data(&made(simple(60.0, 20.0, 2, "Mine"), with("Stock", looks("StgStock"))), MODEL, TRAINER)));
    }

    #[test]
    fn what_the_skin_lacks_is_not_seen_but_stays_there() {
        let mut stock = simple(60.0, 20.0, 2, "Stock");
        stock.push(entry(MODEL, 5, model("StgBack", "TopN", (0.0, 0.0), true)));
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        skin.remove(3);
        let out = made(skin, stock.clone());
        assert!(drawn(&stock[7].data) && !drawn(&data(&out, MODEL, 5)));
        // The stock platform, with its textures.
        assert_eq!(data(&out, MODEL, 2), stock[3].data);
        assert_eq!((&*data(&out, TEXTURE, 0), &*data(&out, TEXTURE, 1)), (&b"Mine"[..], &b"Stock"[..]));
    }

    #[test]
    fn an_empty_model_of_the_skins_leaves_the_stock_one_there() {
        let (mut skin, mut stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        skin.push(entry(MODEL, 5, model("static", "Static", (0.0, 0.0), false)));
        stock.push(entry(MODEL, 5, model("static", "TopN", (0.0, 0.0), false)));
        assert_eq!(data(&made(skin, stock.clone()), MODEL, 5), stock[7].data);
    }

    #[test]
    fn where_the_code_never_looks_the_skins_empty_models_go_in() {
        let big = |index: i16, kind: i16| entry(kind, index, [model("StgBig", "TopN", (0.0, 0.0), true), vec![index as u8; MAX_STAGE / 2]].concat());
        let (mut skin, mut stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        stock.push(big(5, MODEL));
        skin.push(entry(MODEL, 5, model("static", "Static", (0.0, 0.0), false)));
        skin.push(big(6, TEXTURE));
        assert_eq!(data(&made(skin.clone(), stock.clone()), MODEL, 5), skin[7].data);
        skin.push(big(7, TEXTURE));
        assert_eq!(findings(skin.clone(), stock.clone()), [Finding::TooLarge]);
        // Where the stage's code looks at them, they can't go.
        let looks = Place { blind: false, ..MAX_STAGE.into() };
        let one = [simple(60.0, 20.0, 2, "Mine"), vec![big(6, TEXTURE)]].concat();
        assert_eq!(compare(&read(one).outline, &read(stock.clone()).outline, looks).findings, [Finding::TooLarge]);
        // (Some layouts have less.)
        let small = |room: usize| compare(&read(simple(60.0, 20.0, 2, "Mine")).outline, &read(simple(60.0, 20.0, 2, "Stock")).outline, room.into()).findings;
        assert_eq!((small(MAX_STAGE), small(0x400)), (vec![], vec![Finding::TooLarge]));
    }

    #[test]
    fn many_models_are_too_much_however_small_the_file() {
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        let stock = read(simple(60.0, 20.0, 2, "Stock"));
        let many = |skin: &[Entry], shown: usize| compare(&read(skin.to_vec()).outline, &stock.outline, Place { shown, ..MAX_STAGE.into() }).findings;
        assert_eq!(many(&skin, 10_000), []);
        let looks = skin.iter().position(|e| e.kind == MODEL && e.index == 1).unwrap();
        let names: Vec<String> = (0..50).map(|n| format!("Tree{n}")).collect();
        skin[looks].data = forest(&names).into();
        assert_eq!((many(&skin, 60_000), many(&skin, 40_000)), (vec![], vec![Finding::TooLarge]));
    }

    #[test]
    fn a_stage_has_something_to_stand_on_and_something_to_see() {
        assert!(read(simple(60.0, 20.0, 2, "Mine")).outline.is_stage());
        assert!(!read(vec![entry(MISC, 2, collisions(60.0, None))]).outline.is_stage());
        assert!(!read(vec![entry(MODEL, 1, model("StgMine", "TopN", (0.0, 0.0), true))]).outline.is_stage());
    }

    #[test]
    fn a_model_with_two_lists_of_a_name_is_mended() {
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        let whole = skin[2].data.clone();
        assert!(names_hold(&whole) && mended(&whole).is_none());
        skin[2].data = misnamed(&whole).into();
        assert!(!names_hold(&skin[2].data));
        let bytes = stage(skin.clone());
        let read = Read::new(&bytes).unwrap();
        assert!(!read.outline.broken && Read::new(&read.whole(&bytes)).unwrap().whole(b"as it is") == b"as it is");
        let out = made(skin.clone(), simple(60.0, 20.0, 2, "Stock"));
        assert!(names_hold(&data(&out, MODEL, 1)));
        // Two lists of draws are beyond it.
        let twice = whole.windows(6).position(|w| w == [5, 0, 0, 0, 0, 1]).unwrap();
        let mut worse = skin[2].data.to_vec();
        worse[twice] = 4;
        skin[2].data = worse.into();
        assert!(Read::new(&stage(skin)).unwrap().outline.broken);
    }

    #[test]
    fn a_file_that_is_not_packed_gets_packed() {
        let (packed, not) = (stage(simple(60.0, 20.0, 2, "Mine")), loose(simple(60.0, 20.0, 2, "Mine")));
        assert!(Read::new(&packed).unwrap().whole(&packed) == packed && Read::new(&not).unwrap().whole(&not) == packed);
    }

    #[test]
    fn a_broken_file_is_no_stage_and_breaks_nothing() {
        let whole = loose(simple(60.0, 20.0, 2, "Mine"));
        for n in (0..whole.len()).step_by(7) {
            let _ = Read::new(&whole[..n]).map(|r| r.outline.is_stage());
            let mut b = whole.clone();
            b[n] ^= 0xFF;
            if let Some(r) = Read::new(&b) {
                let stock = read(simple(60.0, 20.0, 2, "Stock"));
                let m = compare(&r.outline, &stock.outline, MAX_STAGE.into());
                if m.fits() {
                    fitted(&r, &stock, &m);
                }
            }
        }
    }
}
