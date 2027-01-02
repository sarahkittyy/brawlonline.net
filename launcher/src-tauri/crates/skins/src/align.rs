//! Fitting a costume to the stock costume it stands in for (docs/design/skins-library.md §10.4).
//!
//! Online, a skin must have exactly the skeleton of the costume it stands in for (`skin_check`'s
//! `same_skeletons`, byte for byte): hitboxes and hurtboxes ride on bones, so a bind pose a millionth
//! off is, in time, a different game on the two machines. Most skins people make are the stock
//! model re-exported from a 3D tool, or were made for Brawl's own costume, and differ in what no one
//! sees. [`fit`] puts those right, so the skin plays exactly as the stock costume does:
//!
//! - the bones' records (flags, billboard mode, scale, rotation, translation) and the model's scaling
//!   rule become the stock costume's, where the bones are the same ones (names and parents) and stand
//!   in the same places: float noise, -0.0 for 0.0, 360 for 0 degrees, recomputed flags, a turn
//!   written another way, a bone at rest a hair away. The bind matrices stay the skin's: its mesh was
//!   made for them, and with the stock costume's it tears;
//! - the last bones of the stock costume's body, where the skin's has all before them and not these, are
//!   added (Project+ gave Game & Watch five; skins made for Brawl's or Project M's haven't them). Nothing of
//!   the skin hangs on them: what Project+ draws on them isn't seen;
//! - a model the stock costume lacks is left out (Mario's water pump, which Project+'s Mario hasn't);
//! - the shadow's model is the stock costume's where its bones are other ones, and so is the misc data;
//! - where the caller asks ([`Missing::Add`]), a model only the stock costume has is added.
//!
//! What it can't put right without the skin looking wrong (a moved face bone, another model's bones, a
//! model of another scale) is left as it is, and stays offline only.

use crate::brres_edit::{group_size, read_group, write_group};
use skin_check::{is_shadow, Costume, Model, Refusal};
use std::ops::Deref;

/// Translation and scale: this much plus a thousandth of the value (fighters are about 15 units
/// tall).
pub const MOVE_TOLERANCE: f32 = 0.01;
/// Rotation, in degrees (modulo 360).
pub const TURN_TOLERANCE: f32 = 0.1;
/// Where the values themselves differ by more: how far any bone, or a point [`REACH`] from it, may stand
/// from the stock costume's.
pub const SHIFT_TOLERANCE: f64 = 0.05;
const REACH: f64 = 2.0;
/// Bone flags that only say what a bone's values already are (no transform, fixed translation,
/// rotation and scale, uniform scale): tools recompute them.
const DERIVED_FLAGS: u32 = 0x1F;

/// An archive entry's head: kind, index and group are the first 9 bytes but the size (+4).
const HEAD: usize = 0x20;

/// A stock costume: checked, with what [`fit`] takes from it.
#[derive(Debug, Clone, PartialEq)]
pub struct StockCostume {
    pub costume: Costume,
    /// Every entry of the archive; `raw` (head and data) only of those with a model beside the body's, or
    /// with misc data.
    entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    tag: Tag,
    raw: Vec<u8>,
}

/// What the game finds an entry by: kind, index, group.
type Tag = [u8; 5];

impl Deref for StockCostume {
    type Target = Costume;
    fn deref(&self) -> &Costume {
        &self.costume
    }
}

impl StockCostume {
    /// `file`: as the game loads it.
    pub fn read(file: &[u8]) -> Result<StockCostume, Refusal> {
        let costume = skin_check::check_costume(file)?;
        let arc = crate::costume_check::unpack(file).map_err(Refusal::Malformed)?;
        StockCostume::of(&arc, costume)
    }

    /// `arc`: unpacked, and `costume` its checks.
    pub fn of(arc: &[u8], costume: Costume) -> Result<StockCostume, Refusal> {
        let mut entries = split(arc).ok_or_else(|| Refusal::Malformed("the archive's entries".into()))?;
        let body = costume.models.first().map(|m| m.entry);
        for (i, e) in entries.iter_mut().enumerate() {
            let model = Some(i) != body && costume.models.iter().any(|m| m.entry == i);
            if !model && !costume.misc.iter().any(|(at, _)| *at == i) {
                e.raw = Vec::new();
            }
        }
        Ok(StockCostume { costume, entries })
    }
}

/// What to do about a model that only the stock costume has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The skin stays offline only.
    Refuse,
    /// It is added from the stock costume (another build's, whose fighter needs it).
    Add,
}

/// What [`fit`] changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fit {
    /// The archive that fits.
    pub arc: Vec<u8>,
    /// Bones whose record changed.
    pub bones: usize,
    /// The largest translation or scale and rotation (degrees) difference, and how far a bone's place
    /// moved.
    pub moved: f32,
    pub turned: f32,
    pub shifted: f64,
    /// Models left out, put in the stock costume's place or added.
    pub dropped: Vec<String>,
    pub replaced: Vec<String>,
    pub added: Vec<String>,
    /// Bones added to the body's model.
    pub given: usize,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    u32_at(b, at).map(|v| v as i32)
}

/// A resource group's entries' data offsets (absolute), the root entry left out.
fn group(b: &[u8], g: usize) -> Option<Vec<usize>> {
    let count = usize::try_from(i32_at(b, g + 4)?).ok().filter(|&c| c <= 4096)?;
    (1..=count).map(|k| usize::try_from(g as i64 + i64::from(i32_at(b, g + 8 + k * 16 + 12)?)).ok()).collect()
}

/// The archive's entries, each padded to 32 bytes.
fn split(arc: &[u8]) -> Option<Vec<Entry>> {
    let count = usize::from(u16::from_be_bytes(arc.get(6..8)?.try_into().ok()?));
    let mut out = Vec::with_capacity(count);
    let mut off = 0x40usize;
    for _ in 0..count {
        let size = usize::try_from(i32_at(arc, off + 4)?).ok()?;
        let end = off + HEAD + size;
        let mut raw = arc.get(off..end)?.to_vec();
        raw.resize(raw.len().next_multiple_of(0x20), 0);
        out.push(Entry { tag: [raw[0], raw[1], raw[2], raw[3], raw[8]], raw });
        off = end.next_multiple_of(0x20);
    }
    Some(out)
}

fn joined(arc: &[u8], entries: &[Entry]) -> Vec<u8> {
    let mut out = arc[..0x40].to_vec();
    out[6..8].copy_from_slice(&(entries.len() as u16).to_be_bytes());
    entries.iter().for_each(|e| out.extend_from_slice(&e.raw));
    out
}

/// A model in an entry: where its info block is, and its bones' records by number (offsets in the
/// entry's raw bytes).
struct Place {
    info: usize,
    bones: Vec<usize>,
}

/// An entry's models, in skin_check's order (the BRRES's folders and files).
fn places(raw: &[u8]) -> Option<Vec<Place>> {
    let data = raw.get(HEAD..)?;
    let mut out = Vec::new();
    if !data.starts_with(b"bres") {
        return Some(out);
    }
    let root = usize::from(u16::from_be_bytes(data.get(0x0C..0x0E)?.try_into().ok()?));
    for folder in group(data, root + 8)? {
        for f in group(data, folder)? {
            if data.get(f..f + 4) != Some(b"MDL0".as_slice()) {
                continue;
            }
            let bones_group = f + usize::try_from(i32_at(data, f + 0x14)?).ok()?;
            let mut by_number = Vec::new();
            for at in group(data, bones_group)? {
                by_number.push((usize::try_from(i32_at(data, at + 0x0C)?).ok()?, HEAD + at));
            }
            by_number.sort_unstable();
            if by_number.iter().enumerate().any(|(i, (n, _))| *n != i) {
                return None;
            }
            out.push(Place { info: HEAD + f + skin_check::MDL0_INFO, bones: by_number.into_iter().map(|(_, at)| at).collect() });
        }
    }
    Some(out)
}

/// A canonical skeleton's records: (name, parent, flags, billboard, SRT as 9 raw big-endian floats).
struct Record<'a> {
    name: &'a [u8],
    parent: i32,
    flags: u32,
    billboard: u32,
    values: &'a [u8],
}

const FIXED: usize = 4 + 4 + 4 + 0x24;

fn records(skeleton: &[u8]) -> Option<Vec<Record<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < skeleton.len() {
        let end = at + skeleton[at..].iter().position(|&c| c == 0)?;
        let r = skeleton.get(end + 1..end + 1 + FIXED)?;
        out.push(Record {
            name: &skeleton[at..end],
            parent: i32_at(r, 0)?,
            flags: u32_at(r, 4)?,
            billboard: u32_at(r, 8)?,
            values: &r[12..],
        });
        at = end + 1 + FIXED;
    }
    Some(out)
}

fn float(values: &[u8], k: usize) -> f32 {
    f32::from_be_bytes(values[k * 4..k * 4 + 4].try_into().unwrap())
}

/// The largest translation or scale and rotation difference, when every value is within the tolerances
/// and only derived flags differ.
fn noise(skin: &[Record], stock: &[Record]) -> Option<(f32, f32)> {
    let (mut moved, mut turned) = (0f32, 0f32);
    for (a, b) in skin.iter().zip(stock) {
        if (a.flags ^ b.flags) & !DERIVED_FLAGS != 0 {
            return None;
        }
        for k in 0..9 {
            let (x, y) = (float(a.values, k), float(b.values, k));
            if (3..6).contains(&k) {
                let d = ((x - y + 180.0).rem_euclid(360.0) - 180.0).abs();
                if d.is_nan() || d > TURN_TOLERANCE {
                    return None;
                }
                turned = turned.max(d);
            } else {
                let d = (x - y).abs();
                if d.is_nan() || d > MOVE_TOLERANCE + 1e-3 * y.abs() {
                    return None;
                }
                moved = moved.max(d);
            }
        }
    }
    Some((moved, turned))
}

type Matrix = [[f64; 4]; 3];

/// Each bone's place at rest, from its scale, rotation and translation. The root's scale is left out: the
/// game sets the root to the fighter's own size, whatever the file says (tools that work in inches leave
/// 1/2.54 there). None: a parent comes after its bone.
fn world(bones: &[Record]) -> Option<Vec<Matrix>> {
    let mut out: Vec<Matrix> = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let mut v: [f64; 9] = std::array::from_fn(|k| f64::from(float(b.values, k)));
        if i == 0 && v[..3].iter().all(|s| s.is_finite()) {
            v[..3].fill(1.0);
        }
        let [(sx, cx), (sy, cy), (sz, cz)] = [v[3], v[4], v[5]].map(|a| a.to_radians().sin_cos());
        let turn = [
            [cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz],
            [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz],
            [-sy, sx * cy, cx * cy],
        ];
        let own: Matrix = std::array::from_fn(|r| [turn[r][0] * v[0], turn[r][1] * v[1], turn[r][2] * v[2], v[6 + r]]);
        out.push(match usize::try_from(b.parent) {
            Err(_) => own,
            Ok(p) => {
                let p = out.get(p)?;
                std::array::from_fn(|r| {
                    std::array::from_fn(|c| (0..3).map(|k| p[r][k] * own[k][c]).sum::<f64>() + if c == 3 { p[r][3] } else { 0.0 })
                })
            }
        });
    }
    Some(out)
}

/// How far the bones stand from the stock costume's.
fn shift(skin: &[Record], stock: &[Record]) -> Option<f64> {
    let mut far = 0f64;
    for (a, b) in world(skin)?.iter().flatten().zip(world(stock)?.iter().flatten()) {
        for c in 0..4 {
            let d = (a[c] - b[c]).abs() * if c == 3 { 1.0 } else { REACH };
            far = if d.is_nan() { f64::INFINITY } else { far.max(d) };
        }
    }
    Some(far)
}

/// The stock costume's model that is `m`: the body's by its name or its place among them, a shadow's
/// (of the fighter's, or of what it holds) by being one, any other by its name.
fn counterpart(skin: &Costume, m: &Model, stock: &Costume) -> Option<usize> {
    let (body, stock_body) = (skin.models.first()?.entry, stock.models.first()?.entry);
    let among = |c: &Costume, entry: usize| c.models.iter().enumerate().filter(|(_, x)| x.entry == entry).map(|(i, _)| i).collect::<Vec<_>>();
    if m.entry == body {
        let (ours, theirs) = (among(skin, body), among(stock, stock_body));
        let named = theirs.iter().copied().find(|&i| stock.models[i].name == m.name);
        return named.or_else(|| {
            let at = ours.iter().position(|&i| std::ptr::eq(&skin.models[i], m))?;
            theirs.get(at).copied().filter(|_| ours.len() == theirs.len())
        });
    }
    let held = |n: &str| n.starts_with("Wpn");
    stock.models.iter().position(|x| {
        x.entry != stock_body && if is_shadow(&m.name) { is_shadow(&x.name) && held(&x.name) == held(&m.name) } else { x.name == m.name }
    })
}

/// A bone's record (BrawlLib's MDL0Bone): what of it is written here, and its size.
const BONE: usize = 0xD0;
const BONE_NUMBER: usize = 0x0C;
const BONE_MATRIX: usize = 0x10;
const BONE_VALUES: usize = 0x20;
const BONE_PARENT: usize = 0x5C;
const BONE_CHILD: usize = 0x60;
const BONE_NEXT: usize = 0x64;
const BONE_BEFORE: usize = 0x68;
const BONE_BIND: usize = 0x70;
/// Seen, where no animation says otherwise.
const BONE_SEEN: u32 = 0x100;

fn set(b: &mut [u8], at: usize, v: u32) -> Option<()> {
    b.get_mut(at..at + 4)?.copy_from_slice(&v.to_be_bytes());
    Some(())
}

/// Where `to` is from `from`, as the files write it.
fn from_to(from: usize, to: usize) -> u32 {
    (to as i64 - from as i64) as i32 as u32
}

fn aligned(b: &mut Vec<u8>, to: usize) -> usize {
    b.resize(b.len().next_multiple_of(to), 0);
    b.len()
}

/// `raw`, the entry of a body's model, whose bones are the first of `stock`, with the others of `stock` after
/// them. What grows with them (the list of matrices, the order the bones are placed in, the bones' group) is
/// written again behind the file's names, and the model made to reach there, so nothing else of it moves. None
/// where another file lies behind the model, or it is built another way than the game's.
fn with_last_bones(raw: &[u8], stock: &[Record]) -> Option<Vec<u8>> {
    let places = places(raw)?;
    let [place] = places.as_slice() else { return None };
    let size = usize::try_from(i32_at(raw, 4)?).ok()?;
    let mut b = raw.get(HEAD..HEAD + size)?.to_vec();
    let info = place.info - HEAD;
    let m = info - skin_check::MDL0_INFO;
    let root = usize::from(u16::from_be_bytes(b.get(0x0C..0x0E)?.try_into().ok()?));
    for folder in group(&b, root + 8)? {
        if group(&b, folder)?.iter().any(|&f| f > m) {
            return None;
        }
    }
    let mut bones: Vec<usize> = place.bones.iter().map(|at| at - HEAD).collect();
    let had = bones.len();
    let new = stock.get(had..).filter(|n| !n.is_empty())?;

    // The bone each matrix is (-1: a blend of some).
    let matrices = u32_at(&b, info + 0x1C)?;
    let list = info + usize::try_from(i32_at(&b, info + 0x24)?).ok()?;
    if u32_at(&b, list)? != matrices || matrices > 0xFFFF - new.len() as u32 {
        return None;
    }
    let mut matrix_bones = b.get(list + 4..list + 4 + matrices as usize * 4)?.to_vec();
    (had..stock.len()).for_each(|n| matrix_bones.extend_from_slice(&(n as u32).to_be_bytes()));
    let at = aligned(&mut b, 0x20);
    b.extend_from_slice(&(matrices + new.len() as u32).to_be_bytes());
    b.extend_from_slice(&matrix_bones);
    set(&mut b, info + 0x1C, matrices + new.len() as u32)?;
    set(&mut b, info + 0x24, from_to(info, at))?;

    // The bones, each its parent's last child. (No vertex hangs on them: the bind matrices are the parent's.)
    for (i, r) in new.iter().enumerate() {
        let parent = *bones.get(usize::try_from(r.parent).ok()?)?;
        let name = aligned(&mut b, 4) + 4;
        b.extend_from_slice(&(r.name.len() as u32).to_be_bytes());
        b.extend_from_slice(r.name);
        b.push(0);
        let at = aligned(&mut b, 0x20);
        b.resize(at + BONE, 0);
        set(&mut b, at, BONE as u32)?;
        set(&mut b, at + 4, from_to(at, m))?;
        set(&mut b, at + 8, from_to(at, name))?;
        set(&mut b, at + BONE_NUMBER, (had + i) as u32)?;
        set(&mut b, at + BONE_MATRIX, matrices + i as u32)?;
        set(&mut b, at + 0x14, BONE_SEEN | r.flags & 0xFF)?;
        set(&mut b, at + 0x18, r.billboard)?;
        b[at + BONE_VALUES..at + BONE_VALUES + r.values.len()].copy_from_slice(r.values);
        b.copy_within(parent + BONE_BIND..parent + BONE, at + BONE_BIND);
        set(&mut b, at + BONE_PARENT, from_to(at, parent))?;
        let last = (0..bones.len()).rev().map(|k| bones[k]).find(|&k| {
            let of = i32_at(&b, k + BONE_PARENT).unwrap_or(0);
            of != 0 && k as i64 + i64::from(of) == parent as i64 && i32_at(&b, k + BONE_NEXT) == Some(0)
        });
        match last {
            Some(k) => {
                set(&mut b, k + BONE_NEXT, from_to(k, at))?;
                set(&mut b, at + BONE_BEFORE, from_to(at, k))?;
            }
            None if i32_at(&b, parent + BONE_CHILD)? == 0 => set(&mut b, parent + BONE_CHILD, from_to(parent, at))?,
            None => return None,
        }
        bones.push(at);
    }

    // The order they are placed in: each from its parent's matrix.
    let definitions = m + usize::try_from(i32_at(&b, m + 0x10)?).ok()?;
    let (k, (_, tree)) = read_group(&b, definitions).ok()?.into_iter().enumerate().find(|(_, (name, _))| name == b"NodeTree")?;
    let mut end = tree;
    while *b.get(end)? != 1 {
        end += if b[end] == 2 { 5 } else { 1 };
    }
    let mut order = b[tree..end].to_vec();
    for (i, r) in new.iter().enumerate() {
        let from = u32_at(&b, bones[r.parent as usize] + BONE_MATRIX)?;
        order.push(2);
        order.extend_from_slice(&((had + i) as u16).to_be_bytes());
        order.extend_from_slice(&(from as u16).to_be_bytes());
    }
    order.push(1);
    let at = b.len();
    b.extend_from_slice(&order);
    set(&mut b, definitions + 8 + (k + 1) * 16 + 12, from_to(definitions, at))?;

    // Their group.
    let named: Vec<(Vec<u8>, usize, usize)> = bones
        .iter()
        .zip(stock)
        .map(|(&at, r)| Some((r.name.to_vec(), usize::try_from(at as i64 + i64::from(i32_at(&b, at + 8)?)).ok()?, at)))
        .collect::<Option<_>>()?;
    let at = aligned(&mut b, 4);
    b.resize(at + group_size(named.len()), 0);
    write_group(&mut b, at, &named);
    set(&mut b, m + 0x14, from_to(m, at))?;

    let len = aligned(&mut b, 0x20);
    set(&mut b, m + 4, (len - m) as u32)?;
    set(&mut b, 8, len as u32)?;
    let mut out = raw[..HEAD].to_vec();
    set(&mut out, 4, len as u32)?;
    out.extend_from_slice(&b);
    Some(out)
}

/// `arc` with the last bones of the stock costume's body, where the skin's has all before them and not these, and
/// how many they are.
fn completed(arc: &[u8], skin: &Costume, stock: &StockCostume) -> Option<(Vec<u8>, Costume, usize)> {
    let body = skin.models.first()?;
    let theirs = &stock.models[counterpart(skin, body, stock)?];
    if is_shadow(&body.name) || body.bones >= theirs.bones {
        return None;
    }
    let (rs, rt) = (records(&body.skeleton)?, records(&theirs.skeleton)?);
    if rs.iter().zip(&rt).any(|(a, b)| a.name != b.name || a.parent != b.parent) {
        return None;
    }
    let mut entries = split(arc)?;
    entries[body.entry].raw = with_last_bones(&entries[body.entry].raw, &rt)?;
    let arc = joined(arc, &entries);
    let costume = skin_check::check_unpacked(&arc).ok()?;
    Some((arc, costume, rt.len() - rs.len()))
}

/// `arc` (a costume's archive, unpacked), fitted to `stock` (this file's top); `skin`: the same file,
/// checked. None: it can't be, or nothing differs.
pub fn fit(arc: &[u8], skin: &Costume, stock: &StockCostume, missing: Missing) -> Option<Fit> {
    let out = match completed(arc, skin, stock) {
        Some((whole, costume, given)) => Fit { given, ..of_same_bones(&whole, &costume, stock, missing)? },
        None => of_same_bones(arc, skin, stock, missing)?,
    };
    (out.arc != arc).then_some(out)
}

/// [`fit`], of a body with as many bones as the stock costume's; also when nothing differs.
fn of_same_bones(arc: &[u8], skin: &Costume, stock: &StockCostume, missing: Missing) -> Option<Fit> {
    let mut entries = split(arc)?;
    let mut out = Fit::default();
    // The stock costume's entry each of the skin's stands for, and those to leave out.
    let mut stands: Vec<Option<usize>> = vec![None; entries.len()];
    let mut drop = vec![false; entries.len()];
    let mut met = vec![false; stock.models.len()];
    for (i, entry) in entries.iter_mut().enumerate() {
        let models: Vec<&Model> = skin.models.iter().filter(|m| m.entry == i).collect();
        if models.is_empty() {
            continue;
        }
        let theirs: Vec<Option<usize>> = models.iter().map(|m| counterpart(skin, m, stock)).collect();
        if theirs.iter().all(Option::is_none) {
            drop[i] = true;
            out.dropped.extend(models.iter().map(|m| m.name.clone()));
            continue;
        }
        let places = places(&entry.raw)?;
        if places.len() != models.len() {
            return None;
        }
        for ((m, t), place) in models.iter().zip(theirs).zip(places) {
            let t = t.filter(|&t| !std::mem::replace(&mut met[t], true))?;
            let theirs = &stock.models[t];
            stands[i] = Some(theirs.entry);
            let (rs, rt) = (records(&m.skeleton)?, records(&theirs.skeleton)?);
            let same_bones = rs.len() == rt.len() && rs.len() == place.bones.len() && rs.iter().zip(&rt).all(|(a, b)| a.name == b.name && a.parent == b.parent);
            let shadow = is_shadow(&m.name) && is_shadow(&theirs.name);
            if !same_bones {
                let alone = models.len() == 1 && stock.models.iter().filter(|x| x.entry == theirs.entry).count() == 1;
                let whole = &stock.entries[theirs.entry];
                if !shadow || !alone || whole.raw.is_empty() {
                    return None;
                }
                *entry = whole.clone();
                out.replaced.push(m.name.clone());
                break;
            }
            // (A shadow lies flat on the floor: which way its bones stand shows nowhere.)
            if !shadow {
                if rs.iter().zip(&rt).any(|(a, b)| a.billboard != b.billboard) {
                    return None;
                }
                let (near, shifted) = (noise(&rs, &rt), shift(&rs, &rt));
                if near.is_none() && shifted.is_none_or(|d| d > SHIFT_TOLERANCE) {
                    return None;
                }
                let (moved, turned) = near.unwrap_or_default();
                out.moved = out.moved.max(moved);
                out.turned = out.turned.max(turned);
                out.shifted = out.shifted.max(shifted.unwrap_or_default());
            }
            entry.raw.get_mut(place.info + 8..place.info + 12)?.copy_from_slice(&theirs.scaling_rule.to_be_bytes());
            for ((a, b), &at) in rs.iter().zip(&rt).zip(&place.bones) {
                if a.flags == b.flags && a.billboard == b.billboard && a.values == b.values {
                    continue;
                }
                out.bones += 1;
                // The record: flags (+0x14, the low byte), billboard mode (+0x18), SRT (+0x20..0x44).
                let flags = (u32_at(&entry.raw, at + 0x14)? & !0xFF) | (b.flags & 0xFF);
                entry.raw[at + 0x14..at + 0x18].copy_from_slice(&flags.to_be_bytes());
                entry.raw[at + 0x18..at + 0x1C].copy_from_slice(&b.billboard.to_be_bytes());
                entry.raw[at + 0x20..at + 0x44].copy_from_slice(b.values);
            }
        }
    }
    // The misc data is the stock costume's, in its places.
    if skin.misc != stock.misc {
        skin.misc.iter().for_each(|(i, _)| drop[*i] = true);
    }
    let mut kept: Vec<(Option<usize>, Entry)> = entries.into_iter().zip(stands).zip(drop).filter(|(_, d)| !d).map(|((e, s), _)| (s, e)).collect();
    if skin.misc != stock.misc {
        for (at, _) in &stock.misc {
            kept.insert((*at).min(kept.len()), (Some(*at), stock.entries[*at].clone()));
        }
    }
    // Models only the stock costume has: their entries, before the skin's next one.
    for (at, whole) in stock.entries.iter().enumerate() {
        let theirs: Vec<usize> = stock.models.iter().enumerate().filter(|(_, m)| m.entry == at).map(|(i, _)| i).collect();
        if theirs.iter().all(|&i| met[i]) {
            continue;
        }
        if missing == Missing::Refuse || theirs.iter().any(|&i| met[i]) || whole.raw.is_empty() || kept.iter().any(|(_, e)| e.tag == whole.tag) {
            return None;
        }
        let place = |(s, e): &(Option<usize>, Entry)| s.or_else(|| stock.entries.iter().position(|x| x.tag == e.tag));
        let before = kept.iter().position(|k| place(k).is_some_and(|p| p > at)).unwrap_or(kept.len());
        kept.insert(before, (Some(at), whole.clone()));
        out.added.extend(theirs.iter().map(|&i| stock.models[i].name.clone()));
    }
    let kept: Vec<Entry> = kept.into_iter().map(|(_, e)| e).collect();
    out.arc = joined(arc, &kept);
    // (What was written is what was meant: the checks have the last word.)
    let fits = skin_check::check_unpacked(&out.arc).is_ok_and(|c| skin_check::same_skeletons(&c, stock).is_ok());
    fits.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use skin_check::fixtures::{arc, bones, brres, costume, Bone};

    fn plain(file: &[u8]) -> Vec<u8> {
        crate::costume_check::unpack(file).unwrap()
    }

    fn stock(file: &[u8]) -> StockCostume {
        StockCostume::read(file).unwrap()
    }

    fn fitted(file: &[u8], to: &[u8], missing: Missing) -> Option<Fit> {
        let fit = fit(&plain(file), &skin_check::check_costume(file).unwrap(), &stock(to), missing)?;
        let checked = skin_check::check_unpacked(&fit.arc).unwrap();
        assert_eq!(skin_check::same_skeletons(&checked, &stock(to)), Ok(()));
        Some(fit)
    }

    #[test]
    fn float_noise_is_set_to_the_stock_bones() {
        let mut noisy = bones(4);
        noisy[0].x = -0.0;
        noisy[2].x += 0.004;
        let a = fitted(&costume(&noisy, 0x22), &costume(&bones(4), 0x11), Missing::Refuse).expect("fits");
        assert_eq!(a.bones, 2);
        assert!((a.moved - 0.004).abs() < 1e-4);
    }

    #[test]
    fn a_moved_bone_is_left_as_it_is() {
        let stock = costume(&bones(4), 0x11);
        let mut moved = bones(4);
        moved[2].x = 2.5;
        assert_eq!(fitted(&costume(&moved, 0x11), &stock, Missing::Refuse), None);
        let mut parent = bones(4);
        parent[3].parent = 0;
        assert_eq!(fitted(&costume(&parent, 0x11), &stock, Missing::Refuse), None);
    }

    #[test]
    fn the_same_skeleton_needs_nothing() {
        assert_eq!(fitted(&costume(&bones(4), 0x22), &costume(&bones(4), 0x11), Missing::Refuse), None);
    }

    /// A costume's records by hand: `at` in bone `i` of its first model.
    fn put(file: &mut [u8], i: usize, at: usize, v: f32) {
        let p = places(&file[0x40..]).unwrap();
        let at = 0x40 + p[0].bones[i] + at;
        file[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }

    #[test]
    fn a_turn_written_another_way_fits() {
        // 180 degrees about x, and about both the others: one turn.
        let (mut ours, mut theirs) = (costume(&bones(4), 0x22), costume(&bones(4), 0x11));
        put(&mut theirs, 1, 0x2C, 180.0);
        put(&mut ours, 1, 0x30, 180.0);
        put(&mut ours, 1, 0x34, 180.0);
        let a = fitted(&ours, &theirs, Missing::Refuse).expect("fits");
        assert!(a.shifted < 1e-3);
        // The matrices its mesh was made for stay.
        put(&mut ours, 1, 0x7C, 8.0);
        let a = fitted(&ours, &theirs, Missing::Refuse).expect("fits");
        let at = 0x40 + places(&a.arc[0x40..]).unwrap()[0].bones[1] + 0x7C;
        assert_eq!(a.arc[at..at + 4], 8f32.to_be_bytes());
        // A model made in inches: only the root's scale says so. On another bone it counts.
        put(&mut ours, 0, 0x20, 0.394);
        assert!(fitted(&ours, &theirs, Missing::Refuse).is_some());
        put(&mut ours, 2, 0x20, 0.394);
        assert_eq!(fitted(&ours, &theirs, Missing::Refuse), None);
        put(&mut ours, 2, 0x20, f32::NAN);
        assert_eq!(fitted(&ours, &theirs, Missing::Refuse), None);
    }

    #[test]
    fn the_scaling_rule_is_the_stock_costumes() {
        let mut file = costume(&bones(4), 0x22);
        let info = 0x40 + places(&file[0x40..]).unwrap()[0].info;
        file[info + 11] = 2;
        assert_eq!(fitted(&file, &costume(&bones(4), 0x11), Missing::Refuse).unwrap().arc, costume(&bones(4), 0x22));
    }

    /// A costume of a body, a shadow of `shadow`, and (`pump`) a third model, each its own entry.
    fn parts(shadow: Vec<Bone>, pump: bool) -> Vec<u8> {
        let mut entries = vec![(2, brres(&bones(4), 9, 1)), (2, named(brres(&shadow, 9, 1), b"MyShd"))];
        if pump {
            entries.push((2, named(brres(&bones(2), 9, 1), b"WpnPu")));
        }
        entries.push((4, Vec::new()));
        arc(&entries)
    }

    /// The fixture's model under another name of its length.
    fn named(mut brres: Vec<u8>, name: &[u8; 5]) -> Vec<u8> {
        let at = brres.windows(6).position(|w| w == b"Model\0").unwrap();
        brres[at..at + 5].copy_from_slice(name);
        brres
    }

    #[test]
    fn a_leftover_model_is_left_out_and_a_shadow_is_the_stock_costumes() {
        let (with, without) = (parts(bones(3), true), parts(bones(3), false));
        let a = fitted(&with, &without, Missing::Refuse).unwrap();
        assert_eq!(a.dropped, ["WpnPu"]);
        // The other way: only where the caller has it added.
        assert_eq!(fitted(&without, &with, Missing::Refuse), None);
        let other = parts(bones(2), false);
        let a = fitted(&other, &without, Missing::Refuse).unwrap();
        assert_eq!((a.replaced, a.arc), (vec!["MyShd".to_owned()], without));
    }

    /// A costume of `bones` as the game's are built: a matrix a bone, and no file behind the body's model.
    fn body_alone(bones: &[Bone]) -> Vec<u8> {
        let mut b = brres(bones, 9, 0x11);
        let (root, n) = (0x10, bones.len());
        let folders = group(&b, root + 8).unwrap();
        let m = group(&b, folders[0]).unwrap()[0];
        // (The fixture has a texture there: its folder becomes an empty one.)
        set(&mut b, folders[1] + 4, 0).unwrap();
        // The list of matrices goes behind the names.
        let info = m + skin_check::MDL0_INFO;
        let at = aligned(&mut b, 4);
        set(&mut b, info + 0x1C, n as u32).unwrap();
        set(&mut b, info + 0x24, from_to(info, at)).unwrap();
        b.extend_from_slice(&(n as u32).to_be_bytes());
        (0..n as u32).for_each(|i| b.extend_from_slice(&i.to_be_bytes()));
        let len = b.len();
        set(&mut b, 8, len as u32).unwrap();
        set(&mut b, m + 4, (len - m) as u32).unwrap();
        arc(&[(2, b), (4, Vec::new())])
    }

    #[test]
    fn the_last_bones_of_the_stock_body_are_added() {
        let mut theirs = bones(6);
        theirs[4].parent = 1;
        theirs[5].parent = 1;
        let (ours, stock) = (body_alone(&theirs[..4]), body_alone(&theirs));
        let a = fitted(&ours, &stock, Missing::Refuse).expect("fits");
        assert_eq!((a.given, a.bones), (2, 0));
        let raw = &split(&a.arc).unwrap()[0].raw;
        let p = &places(raw).unwrap()[0];
        // A matrix each, and that matrix is the bone's.
        assert_eq!(u32_at(raw, p.info + 0x1C), Some(6));
        let list = p.info + i32_at(raw, p.info + 0x24).unwrap() as usize;
        assert_eq!((0..7).map(|i| u32_at(raw, list + i * 4).unwrap()).collect::<Vec<_>>(), [6, 0, 1, 2, 3, 4, 5]);
        // Each is the one after its parent's last child.
        let to = |from: usize, at: usize| (from as i64 + i64::from(i32_at(raw, from + at).unwrap())) as usize;
        assert_eq!((to(p.bones[4], BONE_PARENT), to(p.bones[4], BONE_NEXT), to(p.bones[5], BONE_BEFORE)), (p.bones[1], p.bones[5], p.bones[4]));
        // Nothing of the skin's own moved.
        let before = places(&split(&plain(&ours)).unwrap()[0].raw).unwrap();
        assert_eq!(p.bones[..4], before[0].bones);
    }

    #[test]
    fn other_missing_bones_keep_it_as_it_is() {
        let theirs = bones(6);
        // One from the middle: every number after it is another bone.
        let mut ours = theirs.clone();
        ours.remove(3);
        ours[3].parent = 2;
        ours[4].parent = 3;
        assert_eq!(fitted(&body_alone(&ours), &body_alone(&theirs), Missing::Refuse), None);
        // Another file lies behind the model.
        assert_eq!(fitted(&costume(&theirs[..4], 1), &body_alone(&theirs), Missing::Refuse), None);
        // More bones than the stock costume's.
        assert_eq!(fitted(&body_alone(&theirs), &body_alone(&theirs[..4]), Missing::Refuse), None);
    }

    #[test]
    fn a_model_only_the_other_build_has_is_added_where_it_has_it() {
        let with = parts(bones(3), true);
        // (Left out of a skin, its entry's number stays free.)
        let without = fitted(&with, &parts(bones(3), false), Missing::Refuse).unwrap().arc;
        let a = fitted(&without, &with, Missing::Add).unwrap();
        assert_eq!((a.added, a.arc), (vec!["WpnPu".to_owned()], with));
    }
}
