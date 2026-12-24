//! What of a stage's models the game plays by: the bones moving platforms hang on, and those bones' movements.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

const MODELS: &str = "3DModels(NW4R)";
const MOVES: &str = "AnmChr(NW4R)";
const FACES: &str = "AnmTexPat(NW4R)";
const FLOWS: &str = "AnmTexSrt(NW4R)";

/// The bits of a bone's flags that say which of its scale, rotation and translation do nothing.
const PLACE_FLAGS: u8 = 0x1F;

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn shifted(at: usize, by: i32) -> Option<usize> {
    at.checked_add_signed(by as isize)
}

fn text(b: &[u8], at: usize) -> Option<String> {
    let t = b.get(at..)?;
    Some(String::from_utf8_lossy(&t[..t.iter().take(256).position(|&c| c == 0)?]).into_owned())
}

/// A resource group's items: name, place.
fn group(b: &[u8], at: usize) -> Option<Vec<(String, usize)>> {
    let count = usize::try_from(i32_at(b, at + 4)?).ok().filter(|n| *n < 4096)?;
    (1..=count)
        .map(|i| {
            let e = at + 8 + i * 16;
            Some((text(b, shifted(at, i32_at(b, e + 8)?)?)?, shifted(at, i32_at(b, e + 12)?)?))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
struct Bone {
    parent: Option<String>,
    /// Scale, rotation, translation.
    rest: [f32; 9],
    /// Its record in the file.
    at: usize,
}

impl Bone {
    fn same(&self, other: &Bone) -> bool {
        self.rest == other.rest
    }
}

/// One model file (BRRES) of a stage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    models: BTreeMap<String, BTreeMap<String, Bone>>,
    /// The bone animations, in the file's order.
    moves: Vec<(String, Move)>,
    /// How many animations change its textures (a character's face).
    faces: usize,
    /// The same for two with the same bones by name ([`Models::keep`] leaves it).
    pub cast: u64,
    /// About how many bytes of its heap for a stage's models the game takes to show it: measured on a hundred skins, to
    /// some 25 KB for a whole stage. (It copies the materials that an animation changes.)
    pub built: usize,
    /// Something of it is drawn (stages have empty models where another version shows something).
    pub draws: bool,
}

fn bones(b: &[u8], model: usize) -> Option<BTreeMap<String, Bone>> {
    let mut by_place = BTreeMap::new();
    let mut list = group(b, shifted(model, i32_at(b, model + 0x14)?)?)?;
    // (Some have two of one name: the game finds the first.)
    let mut names = std::collections::BTreeSet::new();
    for (name, at) in &mut list {
        if !names.insert(name.clone()) {
            *name = format!("{name}\0{at}");
        }
        by_place.insert(*at, name.clone());
    }
    list.iter()
        .map(|(name, at)| {
            let mut rest = [0f32; 9];
            for (k, v) in rest.iter_mut().enumerate() {
                *v = f32::from_bits(i32_at(b, at + 0x20 + k * 4)? as u32);
            }
            let parent = match i32_at(b, at + 0x5C)? {
                0 => None,
                by => by_place.get(&shifted(*at, by)?).cloned(),
            };
            Some((name.clone(), Bone { parent, rest, at: *at }))
        })
        .collect()
}

/// How many the `list`th list of the MDL0 at `model` has: 8 is its materials and 10 its objects (6 and 8 before furs
/// came in).
fn count(b: &[u8], model: usize, list: usize) -> Option<usize> {
    let list = if i32_at(b, model + 8)? >= 10 { list } else { list - 2 };
    match i32_at(b, model + 0x10 + list * 4)? {
        0 => Some(0),
        at => Some(group(b, shifted(model, at)?)?.len()),
    }
}

/// Whether the MDL0 at `model` has anything to draw.
fn draws(b: &[u8], model: usize) -> Option<bool> {
    Some(count(b, model, 10)? > 0)
}


/// What a list of a model's Definitions (the first of its groups) is called, by the first of its commands.
fn list_name(b: &[u8], list: usize) -> Option<&'static str> {
    match b.get(list)? {
        2 => Some("NodeTree"),
        3 | 5 => Some("NodeMix"),
        _ => None,
    }
}

/// Names, with where each is.
type Lists = Vec<(String, usize)>;

/// The definitions of each MDL0 in the BRRES `b`: where their group is, and the names with where each list is.
fn definitions(b: &[u8]) -> Option<Vec<(usize, Lists)>> {
    let root = usize::from(u16_at(b, 0x0C)?);
    let folder = group(b, root + 8)?.into_iter().find(|(name, _)| name == MODELS);
    let Some((_, folder)) = folder else { return Some(Vec::new()) };
    let mut out = Vec::new();
    for (_, model) in group(b, folder)? {
        let at = i32_at(b, model + 0x10)?;
        if at != 0 {
            let at = shifted(model, at)?;
            out.push((at, group(b, at)?));
        }
    }
    Some(out)
}

/// Whether the game would find every list of every model by its name. It hangs on one that has two of a name.
pub fn names_hold(b: &[u8]) -> bool {
    let all_differ = |lists: &[(String, usize)]| lists.iter().enumerate().all(|(i, (n, _))| lists[..i].iter().all(|(o, _)| o != n));
    definitions(b).is_some_and(|all| all.iter().all(|(_, lists)| all_differ(lists)))
}

/// The BRRES `b` with the right names on its models' lists; None when they have them. (Some tool wrote "DrawOpa" on a
/// NodeMix as well.)
pub fn mended(b: &[u8]) -> Option<Vec<u8>> {
    if names_hold(b) {
        return None;
    }
    let mut out = b.to_vec();
    for (at, lists) in definitions(b)? {
        for (i, (name, list)) in lists.iter().enumerate() {
            let Some(right) = list_name(b, *list).filter(|right| right != name) else { continue };
            // (A name is its length, its letters, and a zero.)
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend_from_slice(&(right.len() as u32).to_be_bytes());
            let by = i32::try_from(out.len() - at).ok()?;
            out.extend_from_slice(right.as_bytes());
            out.push(0);
            let entry = at + 8 + (i + 1) * 16;
            out.get_mut(entry + 8..entry + 12)?.copy_from_slice(&by.to_be_bytes());
        }
    }
    out.resize(out.len().next_multiple_of(0x20), 0);
    let size = (out.len() as u32).to_be_bytes();
    out.get_mut(8..12)?.copy_from_slice(&size);
    Some(out)
}

/// A bone's movement in a CHR0.
#[derive(Debug, Clone, Default)]
struct Track {
    /// Its bytes, without [`PACE`].
    bytes: Vec<u8>,
    /// Where its key frames are in the file.
    keys: Vec<usize>,
}

impl PartialEq for Track {
    fn eq(&self, other: &Track) -> bool {
        self.bytes == other.bytes
    }
}

/// Where key frames have one over the length of the animation. Tools round it differently in the last bit.
const PACE: std::ops::Range<usize> = 4..8;

/// A CHR0.
#[derive(Debug, Clone, Default, PartialEq)]
struct Move {
    frames: usize,
    /// It starts again at its end, and where the file says so.
    round: i32,
    round_at: usize,
    bones: BTreeMap<String, Track>,
}

fn moved(b: &[u8], chr: usize) -> Option<Move> {
    let info = chr + if i32_at(b, chr + 8)? >= 5 { 0x20 } else { 0x1C };
    let frames = usize::from(u16_at(b, info)?);
    let mut out = BTreeMap::new();
    for (name, at) in group(b, shifted(chr, i32_at(b, chr + 0x10)?)?)? {
        let flags = i32_at(b, at + 4)? as u32;
        let mut bytes = flags.to_be_bytes().to_vec();
        let mut value_at = at + 8;
        let mut keys = Vec::new();
        // Scale, rotation and translation, each when it is there: for every axis (or all three as one) the value
        // itself, or where its key frames are.
        for (part, format) in [(flags >> 25) & 3, (flags >> 27) & 7, (flags >> 30) & 3].into_iter().enumerate() {
            if flags & (1 << (22 + part)) == 0 {
                continue;
            }
            let axes = if flags & (1 << (4 + part)) != 0 { 1 } else { 3 };
            for axis in 0..axes {
                let value = i32_at(b, value_at)?;
                if flags & (1 << (13 + part * 3 + axis)) != 0 {
                    bytes.extend(value.to_be_bytes());
                } else {
                    let keys_at = shifted(at, value)?;
                    let from = bytes.len();
                    bytes.extend_from_slice(track(b, keys_at, format, frames)?);
                    // (Those with every frame in them have none.)
                    if format <= 3 {
                        bytes[from..][PACE].fill(0);
                        keys.push(keys_at);
                    }
                }
                value_at += 4;
            }
        }
        out.insert(name, Track { bytes, keys });
    }
    Some(Move { frames, round: i32_at(b, info + 4)?, round_at: info + 4, bones: out })
}

/// The bytes of one key frame track.
fn track(b: &[u8], at: usize, format: u32, frames: usize) -> Option<&[u8]> {
    let keys = usize::from(u16_at(b, at)?);
    let size = match format {
        1 => 16 + keys * 4,
        2 => 16 + keys * 6,
        3 => 8 + keys * 12,
        4 => 8 + frames,
        5 => 8 + frames * 2,
        6 => frames * 4,
        _ => return None,
    };
    b.get(at..at.checked_add(size)?)
}

impl Models {
    pub fn read(b: &[u8]) -> Option<Models> {
        if !b.starts_with(b"bres") {
            return None;
        }
        let root = usize::from(u16_at(b, 0x0C)?);
        let mut out = Models::default();
        let (mut materials, mut flows) = (0, false);
        for (folder, at) in group(b, root + 8)? {
            for (name, file) in group(b, at)? {
                match folder.as_str() {
                    MODELS => {
                        out.draws |= draws(b, file).unwrap_or(true);
                        materials += count(b, file, 8).unwrap_or(0);
                        out.models.insert(name, bones(b, file)?);
                    }
                    FACES => out.faces += 1,
                    FLOWS => flows = true,
                    MOVES => {
                        out.moves.push((name, moved(b, file).unwrap_or_default()));
                    }
                    _ => {}
                }
            }
        }
        let bones = if out.moves.is_empty() { 0 } else { out.models.values().map(BTreeMap::len).sum() };
        out.built = 980 * out.models.len() + materials * (250 + 230 * usize::from(out.faces > 0) + 820 * usize::from(flows)) + 30 * bones;
        let mut names = std::hash::DefaultHasher::new();
        out.models.values().for_each(|bones| bones.keys().collect::<Vec<_>>().hash(&mut names));
        out.cast = names.finish();
        Some(out)
    }

    /// `bone` of `model` with the bones it hangs on, the bone itself first.
    fn chain(&self, model: &str, bone: &str) -> Option<Vec<(&String, &Bone)>> {
        let bones = self.models.get(model)?;
        let mut out = vec![bones.get_key_value(bone)?];
        while let Some(parent) = &out[out.len() - 1].1.parent {
            if out.len() > bones.len() {
                return None;
            }
            out.push(bones.get_key_value(parent)?);
        }
        Some(out)
    }

    /// Leaves out what isn't needed to compare the bones `of` (model, bone).
    pub fn keep<'a>(&mut self, of: impl Iterator<Item = (&'a str, &'a str)>) {
        let chains: Vec<(String, Vec<String>)> = of.filter_map(|(m, b)| Some((m.to_owned(), self.chain(m, b)?.into_iter().map(|(n, _)| n.clone()).collect()))).collect();
        let bones = |model: Option<&str>, bone: &str| chains.iter().any(|(m, c)| model.is_none_or(|n| n == m) && c.iter().any(|n| n == bone));
        self.models.retain(|m, own| {
            own.retain(|b, _| bones(Some(m), b));
            !own.is_empty()
        });
        for (_, m) in &mut self.moves {
            m.bones.retain(|b, _| bones(None, b));
        }
    }

    /// Where a point of `bone`'s is in the stage, the model at rest.
    pub fn place(&self, model: &str, bone: &str, p: (f32, f32)) -> Option<(f32, f32)> {
        let mut at = [f64::from(p.0), f64::from(p.1), 0.0];
        for (_, Bone { rest, .. }) in self.chain(model, bone)? {
            let r = rest.map(f64::from);
            for (k, v) in at.iter_mut().enumerate() {
                *v *= r[k];
            }
            // (Turned about X, then Y, then Z.)
            for (k, (a, b)) in [(1, 2), (2, 0), (0, 1)].into_iter().enumerate() {
                let (sin, cos) = r[3 + k].to_radians().sin_cos();
                (at[a], at[b]) = (at[a] * cos - at[b] * sin, at[a] * sin + at[b] * cos);
            }
            for (k, v) in at.iter_mut().enumerate() {
                *v += r[6 + k];
            }
        }
        Some((at[0] as f32, at[1] as f32))
    }

    /// Whether its bones are the places a stage starts fighters, items and the camera from.
    pub fn are_positions(&self) -> bool {
        self.models.keys().any(|name| name.to_lowercase().contains("position"))
    }

    pub fn has(&self, model: &str) -> bool {
        self.models.contains_key(model)
    }

    /// (Two files can have a model of one name with other bones.)
    pub fn has_bone(&self, model: &str, bone: &str) -> bool {
        self.models.get(model).is_some_and(|bones| bones.contains_key(bone))
    }

    /// Whether what hangs on `bone` of `model` lies as if it hung on nothing.
    pub fn does_nothing(&self, model: &str, bone: &str) -> bool {
        let at = |p| self.place(model, bone, p) == Some(p);
        self.stands(model, bone) && at((0.0, 0.0)) && at((100.0, 0.0)) && at((0.0, 100.0))
    }

    /// Whether no animation touches a bone `bone` of `model` hangs on.
    pub fn stands(&self, model: &str, bone: &str) -> bool {
        self.chain(model, bone).is_some_and(|c| self.moves.iter().all(|(_, m)| c.iter().all(|(n, _)| !m.bones.contains_key(*n))))
    }

    /// The animation that stands for the one called `name`, the `at`th of `of`'s: the game asks for one by its number, so
    /// it can have another name.
    fn like(&self, name: &str, at: usize, of: &Models) -> Option<&Move> {
        let by_name = self.moves.iter().find(|(n, _)| n == name);
        by_name.or_else(|| self.moves.get(at).filter(|_| self.moves.len() == of.moves.len())).map(|(_, m)| m)
    }

    /// Whether `bone` of `model` can be made to move as it does in `stock` ([`Models::stand_as`]): it hangs on the same
    /// bones, and the animations move them the same.
    pub fn moves_as(&self, stock: &Models, model: &str, bone: &str) -> bool {
        let (Some(own), Some(theirs)) = (self.chain(model, bone), stock.chain(model, bone)) else { return false };
        if own.iter().map(|b| b.0).ne(theirs.iter().map(|b| b.0)) {
            return false;
        }
        let of = |m: &BTreeMap<String, Track>| own.iter().map(|(n, _)| m.get(*n).cloned()).collect::<Vec<_>>();
        let same = stock.moves.iter().enumerate().all(|(at, (name, moved))| {
            let theirs = of(&moved.bones);
            theirs.iter().all(Option::is_none) || self.like(name, at, stock).is_some_and(|m| (m.frames, m.round) == (moved.frames, moved.round) && of(&m.bones) == theirs)
        });
        // (Nor one of its own in the place of one of the stock's.)
        same && self.moves.iter().enumerate().all(|(at, (name, m))| stock.like(name, at, self).is_none_or(|theirs| of(&m.bones) == of(&theirs.bones)))
    }

    /// Whether its animations take as long as those of `stock`, one by one: the stage's code waits for them to end. (For
    /// the face's too: one long one for all the movements keeps it waiting.)
    pub fn times_as(&self, stock: &Models) -> bool {
        self.faces == stock.faces && self.moves.len() == stock.moves.len() && stock.moves.iter().enumerate().all(|(at, (name, theirs))| self.like(name, at, stock).is_some_and(|m| m.frames == theirs.frames))
    }

    /// Has the animations in `file` (this model file's bytes) end where those of `stock` do: one that goes round never does.
    pub fn end_as(&self, stock: &Models, file: &mut [u8]) {
        for (at, (name, theirs)) in stock.moves.iter().enumerate() {
            if let Some(own) = self.like(name, at, stock).filter(|own| own.round != theirs.round) {
                file[own.round_at..own.round_at + 4].copy_from_slice(&theirs.round.to_be_bytes());
            }
        }
    }

    /// Puts the bones `bone` of `model` hangs on where the stock ones are, and has them move by the very same numbers, in `file` (this model file's bytes).
    /// `stock_file`: the bytes of `stock`.
    pub fn stand_as(&self, stock: &Models, model: &str, bone: &str, file: &mut [u8], stock_file: &[u8]) {
        let (Some(own), Some(theirs)) = (self.chain(model, bone), stock.chain(model, bone)) else { return };
        for ((_, a), (_, b)) in own.iter().zip(&theirs).filter(|(a, b)| !a.1.same(b.1)) {
            file[a.at + 0x20..a.at + 0x44].copy_from_slice(&stock_file[b.at + 0x20..b.at + 0x44]);
            // (What the flags say of them: no turn, no scale, ...)
            file[a.at + 0x17] = file[a.at + 0x17] & !PLACE_FLAGS | stock_file[b.at + 0x17] & PLACE_FLAGS;
        }
        for (at, (name, theirs)) in stock.moves.iter().enumerate() {
            let Some(moved) = self.like(name, at, stock) else { continue };
            let keys = |m: &BTreeMap<String, Track>| own.iter().filter_map(|(n, _)| m.get(*n)).flat_map(|t| t.keys.clone()).collect::<Vec<_>>();
            for (to, from) in keys(&moved.bones).into_iter().zip(keys(&theirs.bones)) {
                file[to..][PACE].copy_from_slice(&stock_file[from..][PACE]);
            }
        }
    }
}
