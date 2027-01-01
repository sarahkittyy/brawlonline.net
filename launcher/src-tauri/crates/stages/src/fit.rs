//! Whether a stage skin can take a stock stage's place, and the file that puts it there.
//!
//! A game is only the same on both machines when both stages play the same: so a skin that is to play online gives
//! what is *seen* (its models, textures and scenes) and the stock file everything the game *plays by* (collisions,
//! positions, camera and blast zones, items, the module's data). That works when the skin was made over the same
//! layout: its own collisions lie where the stock ones do.

use crate::collision::{self, Binding, Collisions, Line};
use crate::model::{mended, names_hold, scenes, Models};
use crate::pac::{Archive, Entry, StageFile, MODEL, SCENE, TEXTURE};
use ppo_skins::brres_edit;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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
    /// The model files that go by now and then: it draws random numbers as their animations end.
    pub passing: &'static [i16],
    /// It takes one of its scenes by the hour, and hangs without that one.
    pub by_hour: bool,
    /// It takes its scenes by their number (Yoshi's Island one for each season), and the game closes without one.
    pub by_number: bool,
    /// How the names of the models start whose ground its code turns off for good: nobody ever stands on it.
    pub unused: &'static [&'static str],
    /// The model file its big screen's text hangs on. Without that one's bones it is written across the middle of the stage.
    pub screen: Option<i16>,
    /// The model files, first to last, that it hides: a skin's goes there only when no other is free ([`Match::unseen`]).
    pub hides: Option<(i16, i16)>,
    /// The model file of the Pokémon Trainer, which it draws all of: [`TRAINER`], or Pokémon Stadium 2's own [`STADIUMS_TRAINER`].
    pub trainer: i16,
}

impl From<usize> for Place {
    fn from(room: usize) -> Place {
        Place { room, shown: usize::MAX, waits_for: None, blind: true, cast: None, passing: &[], by_hour: false, by_number: false, unused: &[], screen: None, hides: None, trainer: TRAINER }
    }
}

/// Models from this index up are positions (spawns, camera, items), not seen.
const POSITIONS: i16 = 100;
/// But for this one: where the Pokémon Trainer stands, and all of it is drawn. Many stages have more of their looks there.
/// (A few have more positions.)
pub const TRAINER: i16 = 101;
/// Where he stands on Pokémon Stadium 2, whose changes have their positions in 101 to 104.
pub const STADIUMS_TRAINER: i16 = 110;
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
    /// Which entry of the stage's ARC it is (some files have several of one index, and the game takes the first).
    entry: usize,
    pub models: Models,
}

/// One entry of a stage's ARC, by what the game's heap needs for it.
struct Part {
    kind: i16,
    index: i16,
    size: usize,
    /// Its size where its models draw nothing, and so need their own textures only by name.
    blank: usize,
    built: usize,
    is_seen: bool,
    /// The scenes in it.
    scenes: Vec<String>,
    /// The textures that can be taken out of it, with the size of each.
    textures: Option<Vec<(String, usize)>>,
    /// Those that can be made smaller, each with its size as it is, halved once, twice.
    halves: Vec<(String, Vec<usize>)>,
}

/// What a stage is compared by.
pub struct Outline {
    parts: Vec<Part>,
    collisions: Collisions,
    seen: Vec<Seen>,
    /// The game would hang on one of its models.
    pub broken: bool,
    /// Its collisions at rest. (`bound`: also for ground with points of its own, when its bone moves.)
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
pub(crate) fn is_seen(e: &Entry, real: &Entry) -> bool {
    let models = || real.unpacked().and_then(|b| Models::read(&b));
    // (Other stages have positions at 110, or what is left of something.)
    let is_his = || models().is_some_and(|m| m.is_trainer());
    e.kind == MODEL && (e.index < POSITIONS || (e.index == TRAINER && models().is_some_and(|m| !m.are_positions())) || (e.index == STADIUMS_TRAINER && is_his()))
}

impl Outline {
    fn new(stage: &Archive) -> Outline {
        let size = |e: &Entry| (0x20 + e.data.len()).next_multiple_of(0x20);
        // (One that stands for another takes no room of its own.)
        let textures = |e: &Entry| Some(e).filter(|e| e.kind == TEXTURE).and_then(|e| brres_edit::sizes(&stage.resolve(e)?.unpacked()?));
        let scenes_of = |e: &Entry| Some(e).filter(|e| e.kind == SCENE).and_then(|e| Some(scenes(&stage.resolve(e)?.unpacked()?))).unwrap_or_default();
        let blank = |e: &Entry| size(e) - if e.kind == MODEL { brres_edit::textures_take(&e.data) } else { 0 };
        let halves = |e: &Entry| Some(e).filter(|e| e.kind == TEXTURE && e.data.starts_with(b"bres")).map_or_else(Vec::new, |e| brres_edit::halves(&e.data));
        let part = |e: &Entry| Part { halves: halves(e), kind: e.kind, index: e.index, size: size(e), blank: blank(e), built: 0, is_seen: stage.resolve(e).is_some_and(|real| is_seen(e, real)), scenes: scenes_of(e), textures: textures(e) };
        let mut parts: Vec<Part> = stage.entries.iter().map(part).collect();
        let are_seen = || stage.entries.iter().enumerate().zip(&parts).filter(|(_, p)| p.is_seen).map(|(e, _)| e);
        let one = |(entry, e): (usize, &Entry)| Some(Seen { index: e.index, entry, models: Models::read(&stage.resolve(e)?.unpacked()?)? });
        let seen: Vec<Seen> = are_seen().filter_map(one).collect();
        let mut collisions = collision::read(stage);
        let mut lines = collisions.at_rest(|b, p| seen.iter().find_map(|s| s.models.place(&b.model, &b.bone, p)));
        let moves = |b: &Binding| seen.iter().any(|s| s.models.has_bone(&b.model, &b.bone) && !s.models.stands(&b.model, &b.bone));
        let loose = collisions.loose.clone();
        let (moving, still) = std::mem::take(&mut collisions.loose).into_iter().partition(moves);
        collisions.loose = still;
        let moving: Vec<Binding> = moving;
        for b in moving {
            if !collisions.bound.contains(&b) {
                collisions.bound.push(b);
            }
        }
        for l in &mut lines {
            l.bound = l.bound.or_else(|| l.loose.and_then(|n| collisions.bound.iter().position(|b| *b == loose[n])));
        }
        let broken = are_seen().filter(|(_, e)| !e.data.is_empty()).any(|(_, e)| e.unpacked().is_none_or(|b| !names_hold(&b)));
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

    /// The lines of the platform on `b`, at rest.
    fn lines_on<'a>(&'a self, b: &'a Binding) -> impl Iterator<Item = &'a Line> {
        self.lines.iter().filter(move |l| l.bound.is_some_and(|n| self.collisions.bound[n] == *b))
    }

    /// Its platform on `b` is the one `of` has on `theirs`: it has its name, or lies over it. (Some rest elsewhere, and
    /// are where they belong only as they move.)
    fn is_over(&self, b: &Binding, theirs: &Binding, of: &Outline) -> bool {
        if b == theirs {
            return true;
        }
        let theirs: Vec<Line> = of.lines_on(theirs).copied().collect();
        self.lines_on(b).filter(|l| l.floor).any(|l| collision::farthest(&[*l], &theirs, 200.0) <= 2.0 * NEAR)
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

    /// The files with what is drawn of it (not the model files `hidden`), and those of its textures.
    pub fn looks(&self, hidden: Option<(i16, i16)>) -> Vec<Arc<[u8]>> {
        let is_hidden = |index: i16| hidden.is_some_and(|(first, last)| (first..=last).contains(&index));
        let drawn = self.outline.seen.iter().filter(|s| !is_hidden(s.index)).map(|s| &self.file.stage.entries[s.entry]);
        let textures = self.file.stage.entries.iter().filter(|e| e.kind == TEXTURE);
        // (The first of the scenes: a stage with several goes from one to another.)
        let scene = self.file.stage.entries.iter().find(|e| e.kind == SCENE);
        drawn.chain(textures).chain(scene).filter_map(|e| self.file.stage.resolve(e)?.unpacked()).collect()
    }

    /// The lines of its ground, at rest.
    pub fn ground(&self) -> impl Iterator<Item = &Line> {
        self.outline.lines.iter().filter(|l| l.floor)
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
    waits_for: Option<i16>,
    /// The skin's characters where the stock stage has none, or others, and what goes by in another time: they stay out.
    out: Vec<i16>,
    /// The model files of the stock stage whose platforms are drawn as they are: the skin has none for them, or one that
    /// goes another way.
    shown: Vec<i16>,
    /// What of the skin's model files goes that other way, and isn't seen: the bones.
    folded: Vec<(i16, Vec<String>)>,
    /// The stock stage's scenes stay ([`Place::by_hour`], [`Place::by_number`]).
    own_scenes: bool,
    /// Something of the skin's is where the stage's code hides it ([`Place::hides`]), or shows it lying ([`Models::askew`]).
    pub unseen: bool,
    /// The skin's textures that are halved, and how often, so that there is room for it: by its entries.
    smaller: Smaller,
}

/// Of some of a skin's entries, by their place in its ARC: how often each texture is halved.
type Smaller = BTreeMap<usize, BTreeMap<String, usize>>;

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
    let no_screen = |own: &&Seen| own.models.draws && place.screen == Some(own.index) && stock.at(own.index).is_some_and(|s| s.models.cast != own.models.cast);
    let aside: Vec<i16> = skin.seen.iter().filter(|own| !moved.iter().any(|(from, to)| *from == own.index || *to == own.index)).filter(|own| draws_its_own(own) || no_screen(own)).map(|s| s.index).collect();
    let put = |at: i16| moved.iter().find(|(_, to)| *to == at).and_then(|(from, _)| skin.at(*from)).or_else(|| skin.at(at));
    // (A platform the skin has nothing for stays the stock one.)
    let same = |(b, s): (&Binding, &Seen)| aside.contains(&s.index) || put(s.index).is_none_or(|own| !own.models.draws || own.models.moves_as(&s.models, &b.model, &b.bone));
    // (The skin's platforms are put where the stock ones stand.)
    let own = skin.collisions.at_rest(|b, p| {
        let theirs = stock.bound().find(|(s, _)| *s == b).filter(|of| same(*of));
        theirs.map_or_else(|| skin.seen.iter().find_map(|s| s.models.place(&b.model, &b.bone, p)), |(_, s)| s.models.place(&b.model, &b.bone, p))
    });
    // (Ground can hang on a bone the stock stage doesn't have, and lies where it is written. The skin's own would take it along.)
    let has = |s: &Seen, b: &Binding| s.models.has_bone(&b.model, &b.bone);
    let astray = stock.collisions.bound.iter().filter(|b| !stock.seen.iter().any(|s| has(s, b))).any(|b| skin.seen.iter().any(|s| s.models.draws && has(s, b) && !s.models.does_nothing(&b.model, &b.bone)));
    // (Nor may ground move that stands still in the stock stage.)
    let astray = astray || stock.collisions.loose.iter().any(|b| skin.seen.iter().any(|s| s.models.draws && has(s, b) && !s.models.stands(&b.model, &b.bone)));
    // A platform can be in another file of the skin's than of the stock stage's (older versions of a layout have it on
    // the main model). There no animation of the stage's code moves it but that file's own.
    let is_there = |b: &Binding, own: &Seen| stock.bound().any(|(t, s)| t == b && put(s.index).is_some_and(|p| p.index == own.index));
    let (mut shown, mut swings, mut hidden_bones, mut lost) = (Vec::new(), Vec::new(), Vec::new(), false);
    for (b, own) in skin.bound().filter(|(b, s)| s.models.draws && !is_there(b, s)) {
        let goes = own.models.goes(&b.model, &b.bone);
        let under: Vec<_> = stock.bound().filter(|(t, _)| skin.is_over(b, t, stock)).collect();
        if !goes && !under.iter().any(|(t, s)| s.models.goes(&t.model, &t.bone)) {
            continue;
        }
        // (The first bone holds the whole model.)
        lost |= under.is_empty() || under.iter().any(|(_, s)| aside.contains(&s.index)) || (!goes && own.models.is_first(&b.model, &b.bone));
        shown.extend(under.iter().map(|(_, s)| s.index));
        swings.extend(own.models.swings(&b.model, &b.bone));
        hidden_bones.push((own.index, b.bone.clone()));
    }
    let nothing_there = |i: i16| !aside.contains(&i) && put(i).is_none_or(|own| !own.models.draws);
    let without = |(b, s): &(&Binding, &Seen)| nothing_there(s.index) && !s.models.stands(&b.model, &b.bone) && !skin.bound().any(|(o, own)| own.models.draws && skin.is_over(o, b, stock));
    let kept: Vec<(&Binding, &Seen)> = stock.bound().filter(without).collect();
    shown.extend(kept.iter().map(|(_, s)| s.index));
    // (Those are seen as the stock stage has them, so the skin needs no ground there: the clouds of Project+'s Yoshi's
    // Island, which its R layout is without, and so the skins of that.)
    // (Nor where the stock stage's code turned its ground off: Pokémon Stadium 2 still has that of the stadium's changes.)
    let unused = |b: &Binding| place.unused.iter().any(|name| b.model.starts_with(name));
    let spare = |l: &Line| l.bound.map(|n| &stock.collisions.bound[n]).is_some_and(|b| unused(b) || kept.iter().any(|(k, _)| *k == b));
    let distance = collision::distance(&own, &stock.lines, spare, 200.0);
    let mut findings = Vec::new();
    if distance > NEAR {
        findings.push(Finding::OtherLayout);
    }
    let folded_in = |s: &Seen| {
        let mut bones = if stock.moves(s.index) { Vec::new() } else { s.models.along(&swings) };
        bones.extend(hidden_bones.iter().filter(|(i, _)| *i == s.index).map(|(_, b)| b.clone()));
        (s.index, bones)
    };
    let folded: Vec<(i16, Vec<String>)> = skin.seen.iter().map(folded_in).filter(|(_, bones)| !bones.is_empty()).collect();
    let in_time = |i: i16| stock.at(i).zip(put(i)).is_none_or(|(s, own)| !own.models.draws || own.models.times_as(&s.models));
    if !stock.bound().all(same) || astray || lost || !place.waits_for.is_none_or(in_time) {
        findings.push(Finding::OtherMoves);
    }
    let is_cast = |i: i16| place.cast.is_some_and(|(first, last)| (first..=last).contains(&i));
    let passes = |i: i16| place.passing.contains(&i);
    let other = |s: &&Seen| stock.at(s.index).is_none_or(|t| (is_cast(s.index) && t.models.cast != s.models.cast) || !s.models.times_as(&t.models));
    let mut out: Vec<i16> = skin.seen.iter().filter(|s| (is_cast(s.index) || passes(s.index)) && s.models.draws).filter(other).map(|s| s.index).collect();
    // (The trainer of a Pokémon Stadium 2 skin, on another stage.)
    out.extend(skin.at(STADIUMS_TRAINER).filter(|_| place.trainer != STADIUMS_TRAINER).map(|s| s.index));
    let hides = |i: i16| place.hides.is_some_and(|(first, last)| (first..=last).contains(&i));
    let mut free: Vec<i16> = stock.seen.iter().filter(|s| !is_cast(s.index) && !passes(s.index) && place.screen != Some(s.index) && s.models.draws && !stock.moves(s.index) && skin.at(s.index).is_none_or(|own| !own.models.draws)).map(|s| s.index).collect();
    // (The trainer's place last, as most stages have nothing to see there.)
    let trainer = |s: &Seen| s.index == place.trainer && !s.models.draws && skin.at(place.trainer).is_none_or(|own| !own.models.draws);
    free.extend(stock.seen.iter().filter(|s| trainer(s)).map(|s| s.index));
    free.sort_unstable_by_key(|&i| (!hides(i), std::cmp::Reverse(i)));
    let hidden: Vec<i16> = skin.seen.iter().filter(|s| s.models.draws && !out.contains(&s.index) && (stock.at(s.index).is_none() || aside.contains(&s.index)) && !moved.iter().any(|(from, _)| *from == s.index)).map(|s| s.index).collect();
    // (A file whose first model stands by its root bone is only seen as it was made in the trainer's place: the stage's code
    // gives the others a place of their own, and that bone with it. An Umamusume hall lay around the camera, all blue.)
    let is_askew = |i: i16| !place.blind && skin.at(i).is_some_and(|s| s.models.askew);
    let mut hidden = hidden;
    hidden.sort_by_key(|i| !is_askew(*i));
    let mut lies = false;
    for from in hidden {
        let his = free.iter().position(|i| *i == place.trainer).filter(|_| is_askew(from));
        lies |= is_askew(from) && his.is_none();
        match his.map(|at| free.remove(at)).or_else(|| free.pop()) {
            Some(to) => moved.push((from, to)),
            None => {
                findings.push(Finding::HiddenModels);
                break;
            }
        }
    }
    let unseen = lies || moved.iter().any(|(_, to)| hides(*to));
    let scenes_of = |o: &Outline| o.parts.iter().filter(|p| p.kind == SCENE).map(|p| p.scenes.clone()).collect::<Vec<_>>();
    // (The game takes the first file of an index.)
    let scenes_in = |o: &Outline, i: i16| o.parts.iter().find(|p| p.kind == SCENE && p.index == i).map_or(0, |p| p.scenes.len());
    let too_few = || stock.parts.iter().filter(|p| p.kind == SCENE).any(|p| scenes_in(skin, p.index) < scenes_in(stock, p.index));
    let own_scenes = (place.by_hour && scenes_of(skin) != scenes_of(stock)) || (place.by_number && too_few());
    let mut out = Match { distance, findings, moved, aside, slim: place.blind, waits_for: place.waits_for, out, shown, folded, own_scenes, unseen, smaller: Smaller::new() };
    if out.fits() && built(skin, stock, &out) > place.shown {
        out.findings.push(Finding::TooLarge);
    } else if out.fits() && size(skin, stock, &out) > place.room {
        match smaller(skin, stock, &out, place.room) {
            Some(halved) => out.smaller = halved,
            None => out.findings.push(Finding::TooLarge),
        }
    }
    out
}

/// The textures of the skin's to halve so that it is within `room`: always the largest that is left. None when that isn't
/// enough. One that the stock stage has too stays as it is, as the stage's code may draw on it.
fn smaller(skin: &Outline, stock: &Outline, by: &Match, room: usize) -> Option<Smaller> {
    let is_stock = |name: &str| stock.parts.iter().filter_map(|p| p.textures.as_ref()).flatten().any(|(n, _)| n == name);
    let mut left: Vec<(usize, &str, &[usize])> = Vec::new();
    for (n, p) in skin.parts.iter().enumerate().filter(|(_, p)| of_skin(p, skin, stock, by) != Taken::No) {
        left.extend(p.halves.iter().filter(|(name, _)| !is_stock(name)).map(|(name, sizes)| (n, name.as_str(), sizes.as_slice())));
    }
    let mut trial = Match { smaller: Smaller::new(), ..by.clone() };
    while size(skin, stock, &trial) > room {
        let (at, _) = left.iter().enumerate().filter(|(_, (.., sizes))| sizes.len() > 1).max_by_key(|(_, (.., sizes))| sizes[0])?;
        let (n, name, sizes) = &mut left[at];
        *sizes = &sizes[1..];
        *trial.smaller.entry(*n).or_default().entry((*name).to_owned()).or_default() += 1;
    }
    Some(trial.smaller)
}

/// The size of the skin's entry `p` with the textures `times` halved, at most.
fn halved(p: &Part, times: &BTreeMap<String, usize>) -> usize {
    let saved = |(name, sizes): &(String, Vec<usize>)| times.get(name).map_or(0, |n| sizes[0] - sizes[*n]);
    let whole: usize = p.textures.iter().flatten().map(|(_, size)| size).sum();
    (0x20 + brres_edit::AROUND + whole - p.halves.iter().map(saved).sum::<usize>()).next_multiple_of(0x20)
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
        return match stock.at(p.index).is_some_and(|s| s.models.draws) && !by.shown.contains(&p.index) {
            true if by.slim && own.is_some() && !stock.moves(p.index) => Taken::No,
            true => Taken::Blank,
            false => Taken::At(p.index),
        };
    }
    let has_scene = || skin.parts.iter().any(|p| p.kind == SCENE);
    if p.kind == TEXTURE {
        let after = skin.parts.iter().filter(|p| p.kind == TEXTURE).map(|p| p.index + 1).max().unwrap_or(0);
        return if kept(p, skin, stock, by).is_some_and(|size| size > 0) { Taken::At(after + p.index) } else { Taken::No };
    }
    if p.kind == SCENE && has_scene() && !by.own_scenes {
        return Taken::No;
    }
    Taken::At(p.index)
}

/// The stock stage's model files that are drawn as they are.
fn drawn_as_is<'a>(skin: &'a Outline, stock: &'a Outline, by: &'a Match) -> impl Iterator<Item = &'a Models> {
    let own = |i: i16| by.moved.iter().any(|(_, to)| *to == i) || skin.at(i).is_some_and(|s| s.models.draws);
    stock.seen.iter().filter(move |s| s.models.draws && by.shown.contains(&s.index) && !own(s.index)).map(|s| &s.models)
}

/// Whether one of `models` uses the texture `name`, as far as that is known.
fn uses<'a>(mut models: impl Iterator<Item = &'a Models>, name: &str) -> bool {
    models.any(|m| m.textures.as_ref().is_none_or(|own| own.contains(name)))
}

/// How much is taken of the stock stage's texture file `p`: only what its platforms that are drawn as they are use.
/// (All of its textures beside the skin's are often more than there is room for.)
fn kept(p: &Part, skin: &Outline, stock: &Outline, by: &Match) -> Option<usize> {
    drawn_as_is(skin, stock, by).next()?;
    let Some(textures) = &p.textures else { return Some(p.size) };
    let mut own = textures.iter().filter(|(name, _)| uses(drawn_as_is(skin, stock, by), name)).map(|(_, size)| size).peekable();
    own.peek()?;
    Some((0x20 + brres_edit::AROUND + own.sum::<usize>()).next_multiple_of(0x20))
}

/// What is taken of the skin's entry `p`: its models, where the stage shows them, its textures and scenes.
fn of_skin(p: &Part, skin: &Outline, stock: &Outline, by: &Match) -> Taken {
    if !p.is_seen {
        return if p.kind == TEXTURE || (p.kind == SCENE && !by.own_scenes) { Taken::At(p.index) } else { Taken::No };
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
fn parts<'a>(skin: &'a Outline, stock: &'a Outline, by: &'a Match) -> impl Iterator<Item = (&'a Part, usize)> {
    let size = move |p: &Part, taken: Taken| match taken {
        Taken::Blank => p.blank,
        _ if p.kind == TEXTURE => kept(p, skin, stock, by).unwrap_or(0),
        _ => p.size,
    };
    let theirs = stock.parts.iter().map(move |p| (p, of_stock(p, skin, stock, by))).filter(|(_, taken)| *taken != Taken::No).map(move |(p, taken)| (p, size(p, taken)));
    let own = move |(n, p): (usize, &'a Part)| (p, by.smaller.get(&n).map_or(p.size, |times| halved(p, times)));
    theirs.chain(skin.parts.iter().enumerate().filter(|(_, p)| of_skin(p, skin, stock, by) != Taken::No).map(own))
}

/// How much of the game's heap for a stage's file it needs.
fn size(skin: &Outline, stock: &Outline, by: &Match) -> usize {
    0x40 + parts(skin, stock, by).map(|(_, size)| size).sum::<usize>()
}

/// And of the one its models are shown from.
fn built(skin: &Outline, stock: &Outline, by: &Match) -> usize {
    parts(skin, stock, by).map(|(p, _)| p.built).sum()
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
                let is_kept = |name: &str| uses(drawn_as_is(skin, stock, by), name);
                let cut = p.textures.as_ref().and_then(|_| brres_edit::only(&real.unpacked()?, is_kept));
                entries.push(Entry { index: at, data: cut.map_or_else(|| real.data.clone(), Into::into), redirect: -1, ..e.clone() });
                continue;
            }
            Taken::Blank => {
                let mut blank = stock_file.model(e.index).map_or_else(|| real.data.to_vec(), |b| b.to_vec());
                ppo_skins::thumbnails::blank_models(&mut blank);
                // (Smashville's villagers have 1.4 MB of textures in their models' files. With those, there was no room for
                // most skins of it.)
                brres_edit::small_textures(&blank).unwrap_or(blank).into()
            }
        };
        entries.push(Entry { data, redirect: -1, ..e.clone() });
    }
    for (n, (e, p)) in own.entries.iter().zip(&skin.parts).enumerate() {
        let (Taken::At(index), Some(real)) = (of_skin(p, skin, stock, by), own.resolve(e)) else { continue };
        let mut data = real.data.clone();
        if let Some(small) = by.smaller.get(&n).and_then(|times| brres_edit::with_halved(&data, times)) {
            data = small.into();
        }
        if let Some(s) = skin.seen.iter().find(|s| s.entry == n) {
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
            let folded = by.folded.iter().find(|(i, _)| *i == e.index);
            // (The game hangs a platform on the first model of its name in all of the stage's files. That is to be the stock
            // stage's, however the skin's stands or moves.)
            let elsewhere = |b: &&Binding| s.models.has_bone(&b.model, &b.bone) && stock.seen.iter().any(|t| t.index != index && t.models.has_bone(&b.model, &b.bone));
            let mut names: Vec<&str> = stock.collisions.bound.iter().chain(&stock.collisions.loose).filter(elsewhere).map(|b| b.model.as_str()).collect();
            names.sort_unstable();
            names.dedup();
            if folded.is_some() || !names.is_empty() {
                if let Some(was) = (Entry { data: data.clone(), ..e.clone() }).unpacked() {
                    let mut new = was.to_vec();
                    folded.iter().for_each(|(_, bones)| s.models.fold(bones, &mut new));
                    names.iter().for_each(|name| s.models.unname(name, &mut new));
                    data = new.into();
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
    use crate::made_up::{found_second, collisions, entry, keyed, swapping, swinging, textured, loose, misnamed, model, moving, simple, stage, twin, DRAW_LIST, forest, scenes_file, with_faces};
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

    /// A file of textures (name, side): one byte a pixel.
    fn pictures(of: &[(&str, u16)]) -> Vec<u8> {
        let tex = |side: u16| ppo_brawl_assets::formats::brres::build_tex0(1, side, side, &vec![9; usize::from(side).pow(2)]);
        ppo_brawl_assets::formats::brres::build_brres(&of.iter().map(|(name, side)| (*name, tex(*side))).collect::<Vec<_>>(), &[])
    }

    #[test]
    fn a_skin_there_is_no_room_for_gets_smaller_textures() {
        let with = |looks: &str, of: &[(&str, u16)]| {
            let mut s = simple(60.0, 20.0, 2, looks);
            s[5].data = pictures(of).into();
            s
        };
        let stock = read(with("Stock", &[("Screen", 256)]));
        let skin = read(with("Mine", &[("Grass", 128), ("Screen", 256), ("Sky", 256)]));
        let whole = size(&skin.outline, &stock.outline, &compare(&skin.outline, &stock.outline, MAX_STAGE.into()));
        let sides = |room: usize| {
            let m = compare(&skin.outline, &stock.outline, room.into());
            if !m.fits() {
                return Err(m.findings);
            }
            let (file, size) = fitted(&skin, &stock, &m);
            assert!(size <= room, "{size} in {room}");
            let textures = data(&StageFile::read(&file).unwrap().stage, TEXTURE, 0);
            // (One byte a pixel, behind a head of 0x40.)
            Ok(brres_edit::halves(&textures).iter().map(|(name, sizes)| (name.clone(), (sizes[0] - 0x40).isqrt())).collect::<Vec<_>>())
        };
        let are = |of: &[(&str, usize)]| Ok(of.iter().map(|(n, side)| (n.to_string(), *side)).collect::<Vec<_>>());
        assert_eq!(sides(whole), are(&[("Grass", 128), ("Screen", 256), ("Sky", 256)]));
        // The largest first, and never one the stock stage has too: its code may draw on it.
        assert_eq!(sides(whole - 1000), are(&[("Grass", 128), ("Screen", 256), ("Sky", 128)]));
        assert_eq!(sides(whole - 65_000), are(&[("Grass", 64), ("Screen", 256), ("Sky", 64)]));
        assert_eq!(sides(whole - 80_000), Err(vec![Finding::TooLarge]));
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

    /// A stage whose platform swings, on the model `name` in the file `at`.
    fn swing(looks: &str, name: &str, at: i16, far: f32) -> Vec<Entry> {
        let mut s = simple(60.0, 20.0, at, looks);
        s[0].data = collisions(60.0, Some((name, "Plat"))).into();
        s[3].data = swinging(&moving(name, "Plat", (0.0, 20.0), 600), far).into();
        s
    }

    fn goes(a: &Archive, index: i16, name: &str) -> bool {
        Models::read(&data(a, MODEL, index)).unwrap().goes(name, "Plat")
    }

    #[test]
    fn a_platform_that_goes_another_way_in_another_file_is_folded_and_the_stock_one_seen() {
        // (The game stands fighters on the stock one: the skin's was drawn elsewhere, bug reports #1038 and #1041.)
        let stock = swing("Stock", "StgPlat", 80, 38.0);
        let mut skin = swing("Mine", "StgOld", 3, 50.0);
        // Its rope is in one more file, and swings along.
        skin.push(entry(MODEL, 4, swinging(&moving("StgRope", "Rope", (0.0, 40.0), 600), 50.2)));
        let free = |mut s: Vec<Entry>| {
            s.extend([3, 4].map(|i| entry(MODEL, i, model("StgBack", "TopN", (0.0, 0.0), true))));
            s
        };
        let out = made(skin, free(stock.clone()));
        assert_eq!(data(&out, MODEL, 80), stock[3].data);
        assert_eq!(&*data(&out, TEXTURE, 1), b"Stock");
        for (index, name, bone) in [(3, "StgOld", "Plat"), (4, "StgRope", "Rope")] {
            let there = Models::read(&data(&out, MODEL, index)).unwrap();
            assert!(!there.goes(name, bone));
            assert_eq!((there.place(name, bone, (0.0, 0.0)).unwrap().1, there.place(name, bone, (10.0, 0.0))), (if index == 3 { 20.0 } else { 40.0 }, there.place(name, bone, (0.0, 0.0))));
        }
        // One of the stock one's name can rest elsewhere.
        let mut skin = swing("Mine", "StgPlat", 3, 50.0);
        skin[3].data = swinging(&moving("StgPlat", "Plat", (0.0, 0.0), 600), 50.0).into();
        let out = made(skin, free(stock.clone()));
        assert!(goes(&out, 80, "StgPlat") && !goes(&out, 3, "StgPlat"));
        // (The game would hang the platform on the first model of the name.)
        assert!(!Models::read(&data(&out, MODEL, 3)).unwrap().has("StgPlat"));
        // What moves some other way isn't the platform's.
        let mut skin = swing("Mine", "StgOld", 3, 50.0);
        skin.push(entry(MODEL, 4, swinging(&moving("StgRing", "Plat", (0.0, 40.0), 600), 9.0)));
        let out = made(skin, free(stock));
        assert!(goes(&out, 4, "StgRing") && !goes(&out, 3, "StgOld"));
    }

    #[test]
    fn a_platform_that_goes_where_the_stock_ground_stands_still_is_no_skin_of_the_stage() {
        let mut stock = swing("Stock", "StgPlat", 80, 38.0);
        stock[3].data = model("StgPlat", "Plat", (0.0, 20.0), true).into();
        // (It lies on the stock stage's own platform: that one is seen.)
        stock.push(entry(MODEL, 3, model("StgBack", "TopN", (0.0, 0.0), true)));
        let out = made(swing("Mine", "StgOld", 3, 50.0), stock.clone());
        assert_eq!(data(&out, MODEL, 80), stock[3].data);
        // Without one there, nothing would be.
        stock[0].data = collisions(60.0, None).into();
        let mut skin = swing("Mine", "StgOld", 3, 50.0);
        skin[3].data = swinging(&moving("StgOld", "Plat", (0.0, 0.0), 600), 50.0).into();
        assert_eq!(findings(skin, stock), [Finding::OtherMoves]);
    }

    #[test]
    fn a_platform_the_skin_cannot_hide_is_no_skin_of_the_stage() {
        // It stands still, on the bone all of its model hangs on.
        let mut skin = swing("Mine", "StgOld", 3, 50.0);
        skin[3].data = model("StgOld", "Plat", (0.0, 20.0), true).into();
        let mut stock = swing("Stock", "StgPlat", 80, 38.0);
        stock.push(entry(MODEL, 3, model("StgBack", "TopN", (0.0, 0.0), true)));
        assert_eq!(findings(skin, stock), [Finding::OtherMoves]);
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
        // (What one does next, and when, the stage's code draws by lot as an animation ends.)
        let busy = |looks: &str, frames: u16| [simple(60.0, 20.0, 2, looks), vec![entry(MODEL, 31, moving(looks, "Lfoot1", (0.0, 0.0), frames))]].concat();
        assert_eq!(put(busy("Mine", 60), busy("Stock", 60)), [0i16; 0]);
        assert_eq!(put(busy("Mine", 30), busy("Stock", 60)), [31]);
        // (What goes by keeps the skin's bones, as long as it takes the stock one's time. Nothing else takes its place.)
        let by = |skin: Vec<Entry>, stock: Vec<Entry>| compare(&read(skin).outline, &read(stock).outline.small(), Place { passing: &[31], ..MAX_STAGE.into() });
        assert_eq!(by(busy("Mine", 60), with("Stock", "TopN", true)).out, [31]);
        assert_eq!(by(with("Mine", "TopN", true), with("Stock", "Lfoot1", true)).out, [0i16; 0]);
        assert_eq!(by(busy("Mine", 30), busy("Stock", 60)).out, [31]);
        assert_eq!(by([simple(60.0, 20.0, 2, "Mine"), vec![entry(MODEL, 40, model("Mine", "Lfoot1", (0.0, 0.0), true))]].concat(), busy("Stock", 60)).findings, [Finding::HiddenModels]);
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
    fn a_stage_that_takes_its_scene_by_the_hour_keeps_its_own() {
        let with = |looks: &str, scenes: &[&str]| {
            let mut s = simple(60.0, 20.0, 2, looks);
            s[6].data = scenes_file(looks, scenes).into();
            s
        };
        let on = |by_hour: bool, skin: Vec<Entry>| {
            let (skin, stock) = (read(skin), read(with("Stock", &["Asa", "Yoru"])));
            let m = compare(&skin.outline, &stock.outline, Place { by_hour, ..MAX_STAGE.into() });
            StageFile::read(&fitted(&skin, &stock, &m).0).unwrap().stage.entries.iter().filter(|e| e.kind == SCENE).map(|e| e.data.clone()).collect::<Vec<_>>()
        };
        let (one, same) = (with("Mine", &["Rain"]), with("Mine", &["Asa", "Yoru"]));
        assert_eq!(on(false, one.clone()), [one[6].data.clone()]);
        assert_eq!(on(true, one), [with("Stock", &["Asa", "Yoru"])[6].data.clone()]);
        assert_eq!(on(true, same.clone()), [same[6].data.clone()]);
    }

    #[test]
    fn a_stage_that_counts_its_scenes_keeps_its_own_when_the_skin_has_fewer() {
        let with = |looks: &str, files: &[&[&str]]| {
            let mut s = simple(60.0, 20.0, 2, looks);
            s.pop();
            s.extend(files.iter().enumerate().map(|(i, scenes)| entry(SCENE, i as i16, scenes_file(looks, scenes))));
            s
        };
        let on = |by_number: bool, skin: Vec<Entry>, stock: Vec<Entry>| {
            let (skin, stock) = (read(skin), read(stock));
            let m = compare(&skin.outline, &stock.outline, Place { by_number, ..MAX_STAGE.into() });
            m.own_scenes
        };
        // A season each, as Yoshi's Island has them; WarioWare's skins have a file for each of theirs (bug report #1110).
        let seasons: &[&[&str]] = &[&["S1", "S2", "S3", "S4"]];
        let files: &[&[&str]] = &[&["W1"], &["W2"], &["W3"], &["W4"]];
        assert!(on(true, with("Mine", files), with("Stock", seasons)));
        assert!(on(true, with("Mine", &[&["One"]]), with("Stock", files)));
        assert!(!on(false, with("Mine", files), with("Stock", seasons)));
        // (Their names are the maker's, and there can be more.)
        assert!(!on(true, with("Mine", &[&["A", "B", "C", "D", "E"]]), with("Stock", seasons)));
    }

    #[test]
    fn ground_that_the_stages_code_turns_off_is_no_part_of_the_layout() {
        // Pokémon Stadium 2's floor of ice, on a model that draws nothing (bug report #1110).
        let ice = |looks: &str| {
            let mut s = simple(60.0, 20.0, 2, looks);
            s[0].data = collisions(60.0, Some(("StgIce", "TopN"))).into();
            s.push(entry(MODEL, 7, model("StgIce", "TopN", (0.0, 90.0), false)));
            s
        };
        let mut skin = ice("Mine");
        skin.pop();
        skin[0].data = collisions(60.0, None).into();
        let (skin, stock) = (read(skin), read(ice("Stock")));
        let on = |unused| compare(&skin.outline, &stock.outline, Place { unused, ..MAX_STAGE.into() });
        assert_eq!(on(&[]).findings, [Finding::OtherLayout]);
        let m = on(&["StgIce"]);
        assert_eq!(m.findings, []);
        // (The code finds the ground it turns off by its model.)
        let out = StageFile::read(&fitted(&skin, &stock, &m).0).unwrap().stage;
        assert!(Models::read(&data(&out, MODEL, 7)).unwrap().has("StgIce"));
    }

    #[test]
    fn a_model_goes_where_the_stage_hides_it_only_when_nothing_else_is_free() {
        let drawn = |i: i16| entry(MODEL, i, model(&format!("StgSign{i}"), "TopN", (0.0, 0.0), true));
        let (mut skin, mut stock) = (simple(60.0, 20.0, 2, "Mine"), simple(60.0, 20.0, 2, "Stock"));
        skin.push(drawn(7));
        stock.extend([drawn(20), drawn(30)]);
        let on = |skin: &[Entry], hides| {
            let m = compare(&read(skin.to_vec()).outline, &read(stock.clone()).outline, Place { hides, ..MAX_STAGE.into() });
            assert_eq!(m.findings, []);
            (m.moved, m.unseen)
        };
        assert_eq!(on(&skin, None), (vec![(7, 20)], false));
        assert_eq!(on(&skin, Some((20, 24))), (vec![(7, 30)], false));
        skin.push(drawn(8));
        assert_eq!(on(&skin, Some((20, 24))), (vec![(7, 30), (8, 20)], true));
    }

    #[test]
    fn what_a_screens_text_hangs_on_stays() {
        let with = |looks: &str, more: Vec<Entry>| read(simple(60.0, 20.0, 2, looks).into_iter().chain(more).collect());
        let own = model("StgCrowd", "Seats", (0.0, 0.0), true);
        let stock = with("Stock", vec![entry(MODEL, 3, model("StgScreen", "Text", (0.0, 50.0), true)), entry(MODEL, 4, model("StgBack", "TopN", (0.0, 0.0), true))]);
        let on = |skin: &Read, screen| {
            let m = compare(&skin.outline, &stock.outline, Place { screen, ..MAX_STAGE.into() });
            assert_eq!(m.findings, []);
            StageFile::read(&fitted(skin, &stock, &m).0).unwrap().stage
        };
        let skin = with("Mine", vec![entry(MODEL, 3, own.clone())]);
        assert_eq!(&*data(&on(&skin, None), MODEL, 3), &own[..]);
        let out = on(&skin, Some(3));
        assert!(Models::read(&data(&out, MODEL, 3)).unwrap().has("StgScreen") && !drawn(&data(&out, MODEL, 3)));
        assert_eq!(&*data(&out, MODEL, 4), &own[..]);
        // The stock stage's screen in the skin's looks is as good.
        let same = with("Mine", vec![entry(MODEL, 3, textured(&model("StgScreen", "Text", (0.0, 50.0), true), "Mine"))]);
        assert!(drawn(&data(&on(&same, Some(3)), MODEL, 3)));
    }

    #[test]
    fn the_textures_an_animation_swaps_in_are_known() {
        let of = |file: &[u8]| Models::read(file).unwrap().textures.map(|t| t.into_iter().collect::<Vec<_>>());
        let file = swapping("StgKumo", [&["Kumo.1", "Kumo.2"], &["Iro"]]);
        assert_eq!(of(&file).unwrap(), ["Iro", "Kumo.1", "Kumo.2"]);
        // What can't be read may use any.
        let mut cut = file.clone();
        let at = cut.windows(4).position(|w| w == b"PAT0").unwrap();
        cut[at + 0x14] = 0x40;
        assert_eq!(of(&cut), None);
    }

    #[test]
    fn a_wall_can_be_further_off_than_a_floor() {
        let with = |looks: &str, floor: f32, wall: f32| {
            let mut s = simple(60.0, 20.0, 2, looks);
            // (The platform's object is made a wall that stands by itself.)
            let mut ground = collisions(60.0, Some(("StgPlat", "PlatM")));
            let last = ground.len() - 0x6C;
            ground[last + 0x2C..last + 0x6C].fill(0);
            ground[0x28 + 4 * 8 + 16 + 0x0D] = 2;
            for (at, v) in [(0x28 + 4, floor), (0x28 + 12, floor), (0x28 + 20, wall), (0x28 + 28, wall)] {
                ground[at..at + 4].copy_from_slice(&v.to_be_bytes());
            }
            s[0].data = ground.into();
            s
        };
        assert_eq!(findings(with("Mine", 0.0, -23.2), with("Stock", 0.0, -20.0)), []);
        assert_eq!(findings(with("Mine", 0.0, -25.0), with("Stock", 0.0, -20.0)), [Finding::OtherLayout]);
        assert_eq!(findings(with("Mine", 3.2, -20.0), with("Stock", 0.0, -20.0)), [Finding::OtherLayout]);
    }

    #[test]
    fn a_skin_without_the_stock_stages_clouds_shows_the_stock_ones() {
        let clouds = |data: Vec<u8>| {
            let mut s = simple(60.0, 20.0, 80, "Stock");
            let mut ground = collisions(60.0, Some(("StgPlat", "PlatM")));
            let last = ground.len() - 0x6C;
            ground[last + 0x11] = 2;
            // (Its points are the stage's.)
            for at in [0x28 + 20, 0x28 + 28] {
                ground[at..at + 4].copy_from_slice(&20f32.to_be_bytes());
            }
            s[0].data = ground.into();
            s[3].data = data.into();
            s
        };
        let going = || moving("StgPlat", "PlatM", (0.0, 20.0), 600);
        let mut skin = simple(60.0, 20.0, 80, "Mine");
        skin[0].data = collisions(60.0, None).into();
        skin.remove(3);
        assert_eq!(data(&made(skin.clone(), clouds(going())), MODEL, 80), going().into());
        // Not ground that stands still, nor one that the skin has something else for.
        assert_eq!(findings(skin.clone(), clouds(model("StgPlat", "PlatM", (0.0, 20.0), true))), [Finding::OtherLayout]);
        skin.push(entry(MODEL, 80, model("StgMore", "TopN", (0.0, 0.0), true)));
        assert!(findings(skin, clouds(going())).contains(&Finding::OtherLayout));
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
    fn of_two_bones_with_one_name_the_ground_hangs_on_the_one_the_game_finds() {
        let mut twice = simple(60.0, 20.0, 2, "Stock");
        twice[3].data = found_second(&twin(&model("StgPlat", "PlatM", (0.0, 20.0), true), "PlatM")).into();
        let own = Read::new(&stage(twice)).unwrap();
        // (The second hangs on the first: 20 and 90.)
        assert_eq!(own.outline.lines.iter().map(|l| l.from.1).collect::<Vec<_>>(), [0.0, 110.0]);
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
    fn on_stadium_2_the_trainers_place_is_another() {
        // (A skin's sky was put where that stage shows nothing: bug report #1168.)
        let his = |looks: bool| entry(MODEL, STADIUMS_TRAINER, model("PokeTrainer00", "PokeTrainer00", (0.0, 0.0), looks));
        let sign = || entry(MODEL, 20, model("StgSign", "TopN", (0.0, 0.0), true));
        let places = |i: i16| entry(MODEL, i, model("stagePosition_Denki", "Player1", (0.0, 0.0), false));
        let sky = || entry(MODEL, TRAINER, model("StgSky", "TopN", (0.0, 0.0), true));
        let with = |looks: &str, more: Vec<Entry>| read([simple(60.0, 20.0, 2, looks), more].concat());
        let stock = with("Stock", vec![places(TRAINER), his(false), sign()]);
        let stadium = Place { hides: Some((20, 24)), trainer: STADIUMS_TRAINER, ..MAX_STAGE.into() };
        let on = |skin: &Read, stock: &Read, place: Place| {
            let m = compare(&skin.outline, &stock.outline, place);
            assert_eq!(m.findings, []);
            (StageFile::read(&fitted(skin, stock, &m).0).unwrap().stage, m.unseen)
        };
        let (out, unseen) = on(&with("Mine", vec![sky()]), &stock, stadium);
        assert_eq!((data(&out, MODEL, STADIUMS_TRAINER), unseen), (sky().data, false));
        assert_eq!(data(&out, MODEL, TRAINER), places(TRAINER).data);
        // A trainer of the skin's own is seen there, and what else it has goes elsewhere.
        let (out, unseen) = on(&with("Mine", vec![sky(), his(true)]), &stock, stadium);
        assert_eq!((data(&out, MODEL, STADIUMS_TRAINER), data(&out, MODEL, 20), unseen), (his(true).data, sky().data, true));
        // On other stages he stays out, and what they have at that number is theirs.
        for theirs in [places(STADIUMS_TRAINER), his(false)] {
            let other = with("Stock", vec![entry(MODEL, TRAINER, model("PokeTrainer00", "PokeTrainer00", (0.0, 0.0), false)), theirs.clone()]);
            let (out, _) = on(&with("Mine", vec![sky(), his(true)]), &other, MAX_STAGE.into());
            assert_eq!((data(&out, MODEL, TRAINER), data(&out, MODEL, STADIUMS_TRAINER)), (sky().data, theirs.data));
        }
    }

    #[test]
    fn a_model_that_stands_by_its_root_bone_goes_in_the_trainers_place() {
        // (Everywhere else the stage's code puts a place of its own in that bone: bug reports #1253 and #1255.)
        let turned = |i: i16, by: f32| {
            let mut file = model(&format!("StgHall{i}"), "Hall", (0.0, 0.0), true);
            let size = [1f32; 3].map(f32::to_be_bytes).concat();
            // (Behind its size: how far it is turned about X.)
            let at = file.windows(24).position(|w| w[..12] == size[..] && w[12..] == [0; 12]).unwrap() + 12;
            file[at..at + 4].copy_from_slice(&by.to_be_bytes());
            entry(MODEL, i, file)
        };
        let back = |i: i16| entry(MODEL, i, model(&format!("StgBack{i}"), "TopN", (0.0, 0.0), true));
        let his = || entry(MODEL, TRAINER, model("PokeTrainer00", "PokeTrainer00", (0.0, 0.0), false));
        let stock = read([simple(60.0, 20.0, 2, "Stock"), vec![back(20), back(30), his()]].concat());
        let on = |more: Vec<Entry>, blind| {
            let skin = read([simple(60.0, 20.0, 2, "Mine"), more].concat());
            let m = compare(&skin.outline, &stock.outline, Place { blind, ..MAX_STAGE.into() });
            assert_eq!(m.findings, []);
            (m.moved, m.unseen)
        };
        assert_eq!(on(vec![turned(7, 0.0)], false), (vec![(7, 20)], false));
        assert_eq!(on(vec![turned(7, 360.0)], false), (vec![(7, 20)], false));
        assert_eq!(on(vec![turned(7, 90.0)], false), (vec![(7, TRAINER)], false));
        // What needs no such place leaves it to the one that does, and there is only one.
        assert_eq!(on(vec![turned(7, 0.0), turned(8, 90.0)], false), (vec![(8, TRAINER), (7, 20)], false));
        assert_eq!(on(vec![turned(7, 90.0), turned(8, 90.0)], false), (vec![(7, TRAINER), (8, 20)], true));
        // The code most stages run with shows all of them as they are.
        assert_eq!(on(vec![turned(7, 90.0)], true), (vec![(7, 20)], false));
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
    fn a_stock_platform_brings_only_the_textures_it_uses() {
        use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
        let mut stock = simple(60.0, 20.0, 2, "Stock");
        stock[3].data = textured(&stock[3].data, "wood").into();
        let looks = |size: usize| build_brres(&[("wood", build_tex0(1, 8, 4, &[7; 32])), ("hill", build_tex0(1, 8, 4, &vec![8; size]))], &[]);
        stock[5].data = looks(MAX_STAGE).into();
        stock.push(entry(TEXTURE, 1, build_brres(&[("sky", build_tex0(1, 8, 4, &[9; 32]))], &[])));
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        skin.remove(3);
        let out = made(skin.clone(), stock.clone());
        let names = |b: &[u8]| brres_edit::sizes(b).unwrap().into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!((names(&data(&out, TEXTURE, 1)), out.find((TEXTURE, 2)).is_none()), (vec!["wood".to_owned()], true));
        // Without room for those it isn't drawn black: it doesn't fit.
        stock[5].data = build_brres(&[("wood", build_tex0(1, 8, 4, &vec![7; MAX_STAGE]))], &[]).into();
        assert_eq!(findings(skin, stock), [Finding::TooLarge]);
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
    fn several_models_of_one_index_keep_their_own_names() {
        // (Brawl Minus's Yoshi's Story 64 has two of index 0 and of index 1.)
        let mut skin = simple(60.0, 20.0, 2, "Mine");
        // The skin's looks have the platform's name too, so they lose it; behind them an empty model of the same index.
        skin[2].data = model("StgPlat", "PlatM", (0.0, 0.0), true).into();
        let small = entry(MODEL, 1, b"bres\0\0\0\0\0\0\0\x20".iter().copied().chain([0; 0x14]).collect());
        skin.insert(3, small.clone());
        let out = made(skin, simple(60.0, 20.0, 2, "Stock"));
        let of: Vec<_> = out.entries.iter().filter(|e| (e.kind, e.index) == (MODEL, 1)).collect();
        assert_eq!(of.len(), 2);
        assert!(!Models::read(&of[0].unpacked().unwrap()).unwrap().has_bone("StgPlat", "PlatM"));
        assert!(of[1].data == small.data);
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
