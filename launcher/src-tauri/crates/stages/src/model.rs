//! What of a stage's models the game plays by: the bones moving platforms hang on, and those bones' movements.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

const MODELS: &str = "3DModels(NW4R)";
const MOVES: &str = "AnmChr(NW4R)";
const FACES: &str = "AnmTexPat(NW4R)";
const FLOWS: &str = "AnmTexSrt(NW4R)";

/// The bits of a bone's flags that say which of its scale, rotation and translation do nothing.
const PLACE_FLAGS: u8 = 0x1F;
/// Those of them that say that all of it does, and its scale.
const NO_CHANGE: u8 = 1;
const SIZE_ONE: u8 = 8;
/// Names that no bone and no model has.
const NOBODY: &str = "(folded)";
const NO_MODEL: &str = "(looks)";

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

/// Where the thing is that the game finds by `name` in the resource group at `at`. It goes by the group's search tree, and
/// that leads to only one of two with the same name: not always the first.
fn found(b: &[u8], at: usize, name: &str) -> Option<usize> {
    let item = |n: u16| {
        let e = at + 8 + usize::from(n) * 16;
        Some((u16_at(b, e)?, u16_at(b, e + 4)?, u16_at(b, e + 6)?, e))
    };
    let mut from = item(0)?;
    let mut to = item(from.1)?;
    // (Each step goes by one bit of the name, a lower one every time.)
    while from.0 > to.0 {
        let is_set = name.as_bytes().get(usize::from(to.0 >> 3)).is_some_and(|c| c >> (to.0 & 7) & 1 == 1);
        (from, to) = (to, item(if is_set { to.2 } else { to.1 })?);
    }
    let e = to.3;
    if text(b, shifted(at, i32_at(b, e + 8)?)?)? != name {
        return None;
    }
    shifted(at, i32_at(b, e + 12)?)
}

/// The scenes (lights, fog) in the BRRES `b`, in their order.
pub fn scenes(b: &[u8]) -> Vec<String> {
    let of = || group(b, group(b, usize::from(u16_at(b, 0x0C)?) + 8)?.into_iter().find(|(name, _)| name == "AnmScn(NW4R)")?.1);
    of().unwrap_or_default().into_iter().map(|(name, _)| name).collect()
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

/// Where a file has a name: from where it is counted, and the number.
type NameAt = (usize, usize);

/// Writes `name` behind all of the BRRES `file`, for the places `named`.
fn rename(file: &mut Vec<u8>, name: &str, named: impl Iterator<Item = NameAt>) {
    file.resize(file.len().next_multiple_of(4), 0);
    file.extend_from_slice(&(name.len() as u32).to_be_bytes());
    let new = file.len();
    file.extend_from_slice(name.as_bytes());
    file.resize((new + name.len() + 1).next_multiple_of(0x20), 0);
    let size = (file.len() as u32).to_be_bytes();
    file[8..12].copy_from_slice(&size);
    for (from, at) in named {
        file[at..at + 4].copy_from_slice(&((new - from) as u32).to_be_bytes());
    }
}

/// One model file (BRRES) of a stage.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Models {
    models: BTreeMap<String, BTreeMap<String, Bone>>,
    /// Where the file has the names of its models.
    named: Vec<(String, NameAt)>,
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
    /// Its first model's root bone is what stands it up: turned, in another size or far off. (Code that gives a model file a
    /// place of its own puts that in the root bone's.)
    pub askew: bool,
    /// The names of the textures and palettes it is drawn with, those its animations change them for too, when that is known.
    pub textures: Option<BTreeSet<String>>,
}

fn bones(b: &[u8], model: usize) -> Option<BTreeMap<String, Bone>> {
    let mut by_place = BTreeMap::new();
    let list_at = shifted(model, i32_at(b, model + 0x14)?)?;
    let mut list = group(b, list_at)?;
    // (Some have two of one name: the one the game finds keeps it.)
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for (name, at) in &list {
        names.entry(name.clone()).or_insert_with(|| found(b, list_at, name).unwrap_or(*at));
    }
    for (name, at) in &mut list {
        if names[name] != *at {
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

/// The `list`th list of the MDL0 at `model`: 8 is its materials, 10 its objects, 11 and 12 the textures and palettes they
/// use (two less of each before furs came in).
fn listed(b: &[u8], model: usize, list: usize) -> Option<Vec<(String, usize)>> {
    let list = if i32_at(b, model + 8)? >= 10 { list } else { list - 2 };
    match i32_at(b, model + 0x10 + list * 4)? {
        0 => Some(Vec::new()),
        at => group(b, shifted(model, at)?),
    }
}

fn count(b: &[u8], model: usize, list: usize) -> Option<usize> {
    Some(listed(b, model, list)?.len())
}

/// Whether the MDL0 at `model` has anything to draw.
fn draws(b: &[u8], model: usize) -> Option<bool> {
    Some(count(b, model, 10)? > 0)
}


/// The textures and palettes that the PAT0 at `file` draws a model with.
fn swapped_in(b: &[u8], file: usize) -> Option<Vec<String>> {
    // (Version 4 has a place for user data before its name.)
    let counts = file + if i32_at(b, file + 8)? >= 4 { 0x34 } else { 0x30 };
    let mut out = Vec::new();
    for (list, count) in [(0x14, counts), (0x18, counts + 2)] {
        let count = usize::from(u16_at(b, count)?);
        if count == 0 {
            continue;
        }
        let list = shifted(file, i32_at(b, file + list)?)?;
        for n in 0..count {
            out.push(text(b, shifted(list, i32_at(b, list + n * 4)?)?)?);
        }
    }
    Some(out)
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
    /// What of it changes, by what it is (0..9: scale, rotation, translation): its values at [`LOOKS`] moments.
    curves: Vec<(usize, [f32; LOOKS])>,
    /// Where the file has its bone's name.
    named: [NameAt; 2],
}

/// What a root bone may turn its model (degrees), resize it and move it without it counting as [`Models::askew`]: a background
/// half a stage further down is hardly noticed.
const UPRIGHT: [f32; 3] = [5.0, 0.1, 100.0];

/// Whether a bone at `rest` (scale, turn, place) puts what hangs on it elsewhere. (One with no size hides it.)
fn is_askew(rest: &[f32; 9]) -> bool {
    let [turn, size, far] = UPRIGHT;
    let is_turned = rest[3..6].iter().any(|d| ((d + 180.0).rem_euclid(360.0) - 180.0).abs() > turn);
    rest[..3].iter().all(|s| *s != 0.0) && (is_turned || rest[..3].iter().any(|s| (s - 1.0).abs() > size) || rest[6..].iter().any(|d| d.abs() > far))
}

/// How often a movement is looked at.
const LOOKS: usize = 24;
/// Two that are nearer than this all the way are one movement: degrees, or a twentieth of a fighter's height. (Tools
/// write the same swing a little differently.)
const ALIKE: f32 = 1.0;
/// What changes by less stands still: a scale, a turn (which moves the end of a platform by two units) and a place.
const STILL: [f32; 3] = [0.1, 5.0, 2.0];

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
    let list = shifted(chr, i32_at(b, chr + 0x10)?)?;
    for (n, (name, at)) in group(b, list)?.into_iter().enumerate() {
        let flags = i32_at(b, at + 4)? as u32;
        let mut curves = Vec::new();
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
                    let own = track(b, keys_at, format, frames)?;
                    bytes.extend_from_slice(own);
                    let mut curve = [0f32; LOOKS];
                    for (k, v) in curve.iter_mut().enumerate() {
                        *v = value_at_moment(own, format, frames, (k * frames) as f32 / LOOKS as f32).unwrap_or(0.0);
                    }
                    let (low, high) = curve.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), v| (l.min(*v), h.max(*v)));
                    if high - low > STILL[part] {
                        curves.push((part * 3 + axis, curve));
                    }
                    // (Those with every frame in them have none.)
                    if format <= 3 {
                        bytes[from..][PACE].fill(0);
                        keys.push(keys_at);
                    }
                }
                value_at += 4;
            }
        }
        out.insert(name, Track { bytes, keys, curves, named: [(list, list + 8 + (n + 1) * 16 + 8), (at, at)] });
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

/// What the key frames `b` ([`track`]) say at the moment `at`.
fn value_at_moment(b: &[u8], format: u32, frames: usize, at: f32) -> Option<f32> {
    let f32_at = |at: usize| Some(f32::from_bits(i32_at(b, at)? as u32));
    if format > 3 {
        let n = (at as usize).min(frames.checked_sub(1)?);
        return match format {
            4 => Some(f32::from(*b.get(8 + n)?) * f32_at(0)? + f32_at(4)?),
            5 => Some(f32::from(u16_at(b, 8 + n * 2)?) * f32_at(0)? + f32_at(4)?),
            _ => f32_at(n * 4),
        };
    }
    // Its moment, its value and how steep it is there.
    let key = |i: usize| -> Option<(f32, f32, f32)> {
        Some(match format {
            1 => {
                let k = i32_at(b, 16 + i * 4)? as u32;
                let steep = ((k << 20) as i32 >> 20) as f32 / 32.0;
                ((k >> 24) as f32, (k >> 12 & 0xFFF) as f32 * f32_at(8)? + f32_at(12)?, steep)
            }
            2 => {
                let k = 16 + i * 6;
                (f32::from(u16_at(b, k)?) / 32.0, f32::from(u16_at(b, k + 2)?) * f32_at(8)? + f32_at(12)?, f32::from(u16_at(b, k + 4)? as i16) / 256.0)
            }
            _ => (f32_at(8 + i * 12)?, f32_at(12 + i * 12)?, f32_at(16 + i * 12)?),
        })
    };
    let mut before = key(0)?;
    for i in 1..usize::from(u16_at(b, 0)?) {
        let next = key(i)?;
        if at < next.0 {
            let long = next.0 - before.0;
            let t = ((at - before.0) / long).max(0.0);
            let (t2, t3) = (t * t, t * t * t);
            return Some(before.1 * (2.0 * t3 - 3.0 * t2 + 1.0) + next.1 * (3.0 * t2 - 2.0 * t3) + long * (before.2 * (t3 - 2.0 * t2 + t) + next.2 * (t3 - t2)));
        }
        before = next;
    }
    Some(before.1)
}

/// A bone's movement that changes something: how long it takes, and what it does meanwhile.
pub type Swing = (usize, usize, [f32; LOOKS]);

fn alike(a: &Swing, b: &Swing) -> bool {
    a.0.abs_diff(b.0) <= 1 && a.1 == b.1 && a.2.iter().zip(&b.2).all(|(a, b)| (a - b).abs() < ALIKE)
}

impl Models {
    pub fn read(b: &[u8]) -> Option<Models> {
        if !b.starts_with(b"bres") {
            return None;
        }
        let root = usize::from(u16_at(b, 0x0C)?);
        let mut out = Models { textures: Some(BTreeSet::new()), ..Models::default() };
        let (mut materials, mut flows) = (0, false);
        for (folder, at) in group(b, root + 8)? {
            for (n, (name, file)) in group(b, at)?.into_iter().enumerate() {
                match folder.as_str() {
                    MODELS => {
                        // (In the list of them, and in its own head after its lists.)
                        let head = file + if i32_at(b, file + 8)? >= 10 { 0x48 } else { 0x3C };
                        let own = i32_at(b, head).and_then(|by| text(b, shifted(file, by)?)).filter(|own| *own == name).map(|_| (file, head));
                        out.named.extend([Some((at, at + 8 + (n + 1) * 16 + 8)), own].into_iter().flatten().map(|place| (name.clone(), place)));
                        out.draws |= draws(b, file).unwrap_or(true);
                        materials += count(b, file, 8).unwrap_or(0);
                        let used = listed(b, file, 11).zip(listed(b, file, 12)).map(|(t, p)| t.into_iter().chain(p).map(|(n, _)| n));
                        out.textures = out.textures.zip(used).map(|(mut all, own)| {
                            all.extend(own);
                            all
                        });
                        let bones = bones(b, file)?;
                        out.askew |= n == 0 && draws(b, file).unwrap_or(true) && bones.values().any(|b| b.parent.is_none() && is_askew(&b.rest));
                        out.models.insert(name, bones);
                    }
                    FACES => {
                        out.faces += 1;
                        out.textures = out.textures.zip(swapped_in(b, file)).map(|(mut all, own)| {
                            all.extend(own);
                            all
                        });
                    }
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

    /// One of its models is the Pokémon Trainer's.
    pub fn is_trainer(&self) -> bool {
        self.models.keys().any(|name| name.starts_with("PokeTrainer"))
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

    /// How the bones move that `bone` of `model` hangs on, the ones that stand still aside: by each animation.
    pub fn swings(&self, model: &str, bone: &str) -> Vec<Swing> {
        let chain = self.chain(model, bone).unwrap_or_default();
        self.moves.iter().flat_map(|(_, m)| chain.iter().filter_map(|(n, _)| m.bones.get(*n)).flat_map(|t| t.curves.iter().map(|(what, c)| (m.frames, *what, *c)))).collect()
    }

    /// Whether what hangs on `bone` of `model` goes anywhere. (An animation can hold a bone where it is.)
    pub fn goes(&self, model: &str, bone: &str) -> bool {
        !self.swings(model, bone).is_empty()
    }

    /// Whether `bone` of `model` is one that others hang on (the model's first).
    pub fn is_first(&self, model: &str, bone: &str) -> bool {
        self.models.get(model).and_then(|bones| bones.get(bone)).is_some_and(|b| b.parent.is_none())
    }

    /// The bones that move like one of `swings`: those of a platform, and of its ropes and shadow.
    pub fn along(&self, swings: &[Swing]) -> Vec<String> {
        let is = |frames: usize, t: &Track| t.curves.iter().any(|(what, c)| swings.iter().any(|s| alike(s, &(frames, *what, *c))));
        let mut out: Vec<String> = self.moves.iter().flat_map(|(_, m)| m.bones.iter().filter(|(_, t)| is(m.frames, t)).map(|(n, _)| n.clone())).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Takes all that hangs on `bones` out of sight, in `file` (this model file's bytes): they get no size, and no
    /// animation (which would give them one).
    pub fn fold(&self, bones: &[String], file: &mut Vec<u8>) {
        for bone in self.models.values().flat_map(|own| bones.iter().filter_map(|n| own.get(n))) {
            file[bone.at + 0x20..bone.at + 0x2C].fill(0);
            file[bone.at + 0x17] &= !(NO_CHANGE | SIZE_ONE);
        }
        // (The animation finds its bones by name: this one is no bone's.)
        rename(file, NOBODY, self.moves.iter().flat_map(|(_, m)| bones.iter().filter_map(|n| m.bones.get(n))).flat_map(|t| t.named));
    }

    /// Gives `model` a name that nothing looks for, in `file` (this model file's bytes).
    pub fn unname(&self, model: &str, file: &mut Vec<u8>) {
        rename(file, NO_MODEL, self.named.iter().filter(|(name, _)| name == model).map(|(_, place)| *place));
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
