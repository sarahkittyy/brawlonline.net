//! Texture packs that repaint a fighter's costume, made skins of their own (docs/design/skins-library.md
//! §7.4). A pack names each texture after the hash of the game's one it is shown instead of
//! (`tex1_256x256_<hash>_14.png`), so it changes that costume for everyone who plays it. Which costume it
//! is for is found by hashing the card's costumes as Dolphin does.
//!
//! The skin is the game's own costume with the pack's pictures painted into its textures, each in the
//! size and format it has: the skeleton is the stock one's, so it may show online. The pictures the pack
//! came with, usually sharper, stay custom textures: named after the skin's own textures, in
//! `Load/Textures/RSBE01-pplus/.skins/<sha256>`, they show on that skin alone.
//!
//! What stays a texture pack: textures of anything else (stages, menus), sharper copies of the game's own
//! (an HD pack is no new costume), textures several costumes have when nothing says which is meant, and
//! packs of very many costumes.

use crate::brres_edit::{palette_of, TextureSource};
use crate::costume_check::unpack;
use crate::costume_slots::{costume_file_path, masq_path, parse_masq};
use crate::extra_slots::{Image, PPLUS_ROOT};
use crate::fighters::{Fighter, FIGHTERS};
use crate::import::{decode_png, Found};
use crate::library::{on_some_cores, ImportRefusal, ImportResult, Library, SkinSource};
use crate::online::pictures;
use crate::pack::DiscRead;
use crate::texture_packs;
use crate::texture_encode::{decode_dds, encode, encode_indices, rgb5a3, scaled};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::{is_brres, read_resource_group};
use ppo_brawl_assets::formats::gx::{decode_gx, decode_palette, gx_format, gx_image_size, is_paletted, palette_format};
use ppo_brawl_assets::js::{read_i32be, read_u16be, read_u32be};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use twox_hash::XxHash64;

/// Where the skins' sharp pictures are, in Project+'s texture folder (texture_packs.rs lists no such folder).
const SHARP: &str = ".skins";
/// A pack with more textures isn't looked at: a costume has about ten.
const MAX_TEXTURES: usize = 1500;
/// A pack of more costumes stays a pack: each is a skin to switch and an extra slot of its fighter.
const MAX_SKINS: usize = 20;

/// A texture file of a pack, by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    key: Key,
    mips: bool,
    arb: bool,
    palette: Palette,
}

/// A texture of the game: width, height, GX format, and the hash of its first level.
type Key = (u32, u32, u32, u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Palette {
    None,
    /// `$`: whatever its colours are.
    Any,
    Hash(u64),
}

/// `tex1_<w>x<h>[_m]_<hash>[_<palette hash>]_<format>[_arb][_mip<n>]`: the texture, and the level the
/// picture is (0: the texture itself).
fn parse_name(stem: &str) -> Option<(Named, u32)> {
    let low = stem.to_lowercase();
    let mut parts: Vec<&str> = low.strip_prefix("tex1_")?.split('_').collect();
    let mut level = 0;
    let mut arb = false;
    while let Some(last) = parts.last() {
        if let Some(n) = last.strip_prefix("mip") {
            level = n.parse().ok()?;
        } else if *last == "arb" {
            arb = true;
        } else {
            break;
        }
        parts.pop();
    }
    let (w, h) = parts.first()?.split_once('x')?;
    parts.remove(0);
    let mips = parts.first() == Some(&"m");
    if mips {
        parts.remove(0);
    }
    let hash = |s: &str| (s.len() == 16).then(|| u64::from_str_radix(s, 16).ok()).flatten();
    let (texture, palette, format) = match parts[..] {
        [t, f] => (t, Palette::None, f),
        [t, "$", f] => (t, Palette::Any, f),
        [t, p, f] => (t, Palette::Hash(hash(p)?), f),
        _ => return None,
    };
    let key = (w.parse().ok()?, h.parse().ok()?, format.parse().ok()?, hash(texture)?);
    Some((Named { key, mips, arb, palette }, level))
}

/// A picture of the pack: its file, and those of its smaller levels.
struct PackFile {
    named: Named,
    path: PathBuf,
    levels: Vec<(u32, PathBuf)>,
}

/// The textures of a pack, those of one name together.
struct Pack {
    files: Vec<PackFile>,
    by_key: HashMap<Key, Vec<usize>>,
    /// The sizes and formats there are: only the game's textures of these are hashed.
    shapes: BTreeSet<(u32, u32, u32)>,
}

impl Pack {
    fn read(dir: &Path) -> Pack {
        let mut all = Vec::new();
        collect(dir, &mut all);
        all.sort();
        let mut files: Vec<PackFile> = Vec::new();
        let mut levels = Vec::new();
        for path in all {
            let Some((named, level)) = path.file_stem().and_then(|s| parse_name(&s.to_string_lossy())) else { continue };
            if level > 0 {
                levels.push((named, level, path));
            } else if !files.iter().any(|f| f.named == named) {
                files.push(PackFile { named, path, levels: Vec::new() });
            }
        }
        for (named, level, path) in levels {
            if let Some(f) = files.iter_mut().find(|f| f.named == named) {
                f.levels.push((level, path));
            }
        }
        let mut by_key: HashMap<Key, Vec<usize>> = HashMap::new();
        for (i, f) in files.iter().enumerate() {
            by_key.entry(f.named.key).or_default().push(i);
        }
        let shapes = files.iter().map(|f| (f.named.key.0, f.named.key.1, f.named.key.2)).collect();
        Pack { files, by_key, shapes }
    }

    /// The pack's pictures of a texture of the game (more than one: with and without `_m`).
    fn of(&self, t: &GameTexture, file: &[u8]) -> Vec<usize> {
        if !self.shapes.contains(&(t.width, t.height, t.format)) {
            return Vec::new();
        }
        let pixels = &file[t.first_level()];
        let Some(named) = self.by_key.get(&(t.width, t.height, t.format, XxHash64::oneshot(0, pixels))) else { return Vec::new() };
        let palette = t.palette.as_ref().and_then(|p| palette_hash(t.format, pixels, &file[p.data.clone()]));
        let with = |want: &dyn Fn(Palette) -> bool| named.iter().copied().filter(|&i| want(self.files[i].named.palette)).collect::<Vec<_>>();
        let exact = with(&|p| p == palette.map_or(Palette::None, Palette::Hash));
        if exact.is_empty() && palette.is_some() {
            return with(&|p| p == Palette::Any);
        }
        exact
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => collect(&e.path(), out),
            Ok(_) => {
                let name = e.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("tex1_") && (name.ends_with(".png") || name.ends_with(".dds")) {
                    out.push(e.path());
                }
            }
            Err(_) => {}
        }
    }
}

/// The hash Dolphin names a palette by: the colours from the lowest used to the highest.
fn palette_hash(format: u32, pixels: &[u8], colours: &[u8]) -> Option<u64> {
    let (lo, hi) = match format {
        gx_format::C8 => (*pixels.iter().min()?, *pixels.iter().max()?),
        gx_format::C4 => (pixels.iter().map(|b| (b >> 4).min(b & 15)).min()?, pixels.iter().map(|b| (b >> 4).max(b & 15)).max()?),
        _ => return None,
    };
    colours.get(usize::from(lo) * 2..usize::from(hi) * 2 + 2).map(|c| XxHash64::oneshot(0, c))
}

/// A texture in one of the game's files; its ranges are the file's.
#[derive(Debug, Clone)]
struct GameTexture {
    name: String,
    width: u32,
    height: u32,
    format: u32,
    /// Its levels, the texture itself first.
    levels: Vec<Range<usize>>,
    palette: Option<GamePalette>,
}

#[derive(Debug, Clone)]
struct GamePalette {
    /// Where its format is written.
    format_at: usize,
    format: u32,
    data: Range<usize>,
}

impl GameTexture {
    fn first_level(&self) -> Range<usize> {
        self.levels[0].clone()
    }

    fn picture(&self, file: &[u8]) -> Option<Image> {
        let palette = match &self.palette {
            Some(p) => Some(decode_palette(&file[p.data.clone()], p.format, p.data.len() / 2).ok()?),
            None => None,
        };
        let rgba = decode_gx(self.format, &file[self.first_level()], self.width as usize, self.height as usize, palette.as_deref()).ok()?;
        Some(Image { width: self.width, height: self.height, rgba })
    }

    /// What puts `img` in the texture's place, in the format and size it has. None: a format the launcher can't write.
    fn painted(&self, img: &Image) -> Option<Vec<(Range<usize>, Vec<u8>)>> {
        let level = |i: usize| scaled(img, (self.width >> i).max(1), (self.height >> i).max(1));
        let levels = self.levels.iter().enumerate();
        let Some(p) = &self.palette else {
            return levels.map(|(i, at)| Some((at.clone(), encode(self.format, &level(i))?))).collect();
        };
        let px: Vec<[u8; 4]> = level(0).rgba.as_chunks::<4>().0.iter().map(|c| [c[0], c[1], c[2], if c[3] < 16 { 0 } else { c[3] }]).collect();
        let room = (p.data.len() / 2).min(if self.format == gx_format::C4 { 16 } else { 256 });
        if room == 0 {
            return None;
        }
        let colours = palette_of(&px, room);
        let mut writes = levels.map(|(i, at)| Some((at.clone(), encode_indices(self.format, &level(i), &colours)?))).collect::<Option<Vec<_>>>()?;
        let mut data: Vec<u8> = colours.iter().flat_map(|&c| rgb5a3(c).to_be_bytes()).collect();
        data.resize(p.data.len(), 0);
        writes.push((p.data.clone(), data));
        writes.push((p.format_at..p.format_at + 4, palette_format::RGB5A3.to_be_bytes().to_vec()));
        Some(writes)
    }

    /// The bytes of the file that its picture is made of.
    fn bytes(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.levels.iter().cloned().chain(self.palette.iter().map(|p| p.data.clone()))
    }
}

fn meets(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// `img` as the texture `name` of the BRRES `file` (none: its only one), in the format and size it has: the file
/// stays as long as it is. False, and nothing written: no such texture, or its bytes are another's too.
pub(crate) fn repaint(file: &mut [u8], name: Option<&str>, img: &Image) -> bool {
    let mut textures = Vec::new();
    if brres_textures(file, 0..file.len(), &mut textures).is_none() {
        return false;
    }
    let at = match name {
        Some(name) => textures.iter().position(|t| t.name == name),
        None => (textures.len() == 1).then_some(0),
    };
    let Some(at) = at else { return false };
    let t = textures.swap_remove(at);
    let shared = textures.iter().flat_map(GameTexture::bytes).any(|b| t.bytes().any(|a| meets(&a, &b)));
    let Some(writes) = t.painted(img).filter(|w| !shared && w.iter().all(|(at, data)| at.len() == data.len())) else { return false };
    for (at, data) in writes {
        file[at].copy_from_slice(&data);
    }
    true
}

/// The textures of the BRRES at `at` of `file`.
fn brres_textures(file: &[u8], at: Range<usize>, out: &mut Vec<GameTexture>) -> Option<()> {
    let b = &file[at.clone()];
    if !is_brres(b) {
        return None;
    }
    let root = i64::from(read_u16be(b, 0x0C).ok()?);
    let folders = read_resource_group(b, root + 8).ok()?;
    let entries = |folder: &str| -> Vec<(String, i64)> {
        let group = folders.iter().find(|f| f.name == folder).and_then(|f| read_resource_group(b, f.data_offset).ok());
        group.into_iter().flatten().map(|e| (e.name, e.data_offset)).collect()
    };
    let is = |o: i64, tag: &[u8]| usize::try_from(o).ok().and_then(|o| b.get(o..o + 4)) == Some(tag);
    let range = |from: i64, len: usize| -> Option<Range<usize>> {
        let from = usize::try_from(from).ok()?;
        (from.checked_add(len)? <= b.len()).then(|| at.start + from..at.start + from + len)
    };
    let palettes: HashMap<String, GamePalette> = entries("Palettes(NW4R)")
        .into_iter()
        .filter(|(_, o)| is(*o, b"PLT0"))
        .filter_map(|(name, o)| {
            let data = range(o + i64::from(read_i32be(b, o + 0x10).ok()?), usize::from(read_u16be(b, o + 0x1C).ok()?) * 2)?;
            Some((name, GamePalette { format_at: at.start + o as usize + 0x18, format: read_u32be(b, o + 0x18).ok()?, data }))
        })
        .collect();
    for (name, o) in entries("Textures(NW4R)").into_iter().filter(|(_, o)| is(*o, b"TEX0")) {
        let read = || {
            let (width, height) = (u32::from(read_u16be(b, o + 0x1C).ok()?), u32::from(read_u16be(b, o + 0x1E).ok()?));
            let format = read_u32be(b, o + 0x20).ok()?;
            let mut from = o + i64::from(read_i32be(b, o + 0x10).ok()?);
            let mut levels = Vec::new();
            for level in 0..read_i32be(b, o + 0x24).ok()?.clamp(1, 11) {
                let size = gx_image_size(format, (width >> level).max(1) as usize, (height >> level).max(1) as usize).ok()?;
                levels.push(range(from, size)?);
                from += size as i64;
            }
            let palette = if is_paletted(format) { Some(palettes.get(&name)?.clone()) } else { None };
            Some(GameTexture { name: name.clone(), width, height, format, levels, palette })
        };
        out.extend(read().filter(|t| t.width > 0 && t.height > 0));
    }
    Some(())
}

/// The textures of a costume (an unpacked ARC).
fn costume_textures(arc: &[u8]) -> Vec<GameTexture> {
    let mut out = Vec::new();
    let mut at = 0x40usize;
    for _ in 0..read_u16be(arc, 6).unwrap_or(0) {
        let Some(size) = read_i32be(arc, at as i64 + 4).ok().and_then(|s| usize::try_from(s).ok()) else { break };
        let data = at + 0x20..at + 0x20 + size;
        if data.end > arc.len() {
            break;
        }
        at = data.end.div_ceil(0x20) * 0x20;
        brres_textures(arc, data, &mut out);
    }
    out
}

/// A costume on the card (or the disc) with textures of the pack.
struct Seen {
    fighter: &'static Fighter,
    slot: u32,
    no: u32,
    on_disc: bool,
    uses: BTreeSet<usize>,
}

/// A costume's file, unpacked.
fn costume_file(vol: &Fat32Volume, disc: Option<&DiscRead>, kind: u32, no: u32, on_disc: bool) -> Option<Vec<u8>> {
    let packed = if on_disc {
        disc?(costume_file_path("", kind, no)?.trim_start_matches("/pf/"))?
    } else {
        vol.read_file(&costume_file_path(PPLUS_ROOT, kind, no)?).ok()?
    };
    unpack(&packed).ok()
}

/// The costumes with textures of the pack: the card's, or (`on_disc`) the ones it leaves to the disc.
fn seen(pack: &Pack, card: &Path, disc: Option<&DiscRead>, on_disc: bool) -> Vec<Seen> {
    let mut due: Vec<(&'static Fighter, u32, u32)> = Vec::new();
    let Ok(vol) = Fat32Volume::open(card) else { return Vec::new() };
    for f in &FIGHTERS {
        let kind = u32::from(f.kind);
        let Some(masq) = masq_path(PPLUS_ROOT, kind).and_then(|p| vol.read_file(&p).ok()) else { continue };
        let mut had = BTreeSet::new();
        for (slot, no) in parse_masq(&masq).into_iter().enumerate() {
            // (Game & Watch's numbers share files.)
            let Some(path) = costume_file_path(PPLUS_ROOT, kind, u32::from(no)) else { continue };
            let here = matches!(vol.lookup(&path), Ok(Some(_)));
            if here != on_disc && had.insert(path) {
                due.push((f, slot as u32, u32::from(no)));
            }
        }
    }
    drop(vol);
    on_some_cores(&due, |_, &(fighter, slot, no)| {
        let vol = Fat32Volume::open(card).ok()?;
        let arc = costume_file(&vol, disc, u32::from(fighter.kind), no, on_disc)?;
        let uses: BTreeSet<usize> = costume_textures(&arc).iter().flat_map(|t| pack.of(t, &arc)).collect();
        (!uses.is_empty()).then_some(Seen { fighter, slot, no, on_disc, uses })
    })
    .into_iter()
    .flatten()
    .collect()
}

/// The game's pictures of a costume that the pack has: portrait, stock icon, battle portrait.
struct Pictures {
    /// By role ("csp", "stc", "bp"): the pack's files, and the size the game's own has.
    roles: BTreeMap<&'static str, (Vec<usize>, (u32, u32))>,
}

impl Pictures {
    fn of(pack: &Pack, vol: &Fat32Volume, stock: &(Vec<u8>, Vec<GameTexture>), fighter: &Fighter, slot: u32) -> Pictures {
        let mut roles = BTreeMap::new();
        let mut look = |role: &'static str, file: &[u8], textures: &[GameTexture], name: Option<String>| {
            if let Some(t) = textures.iter().find(|t| name.as_ref().is_none_or(|n| t.name == *n)) {
                let files = pack.of(t, file);
                if !files.is_empty() {
                    roles.insert(role, (files, (t.width, t.height)));
                }
            }
        };
        let open = |path: String| {
            let file = vol.read_file(&path).ok()?;
            let mut textures = Vec::new();
            brres_textures(&file, 0..file.len(), &mut textures)?;
            Some((file, textures))
        };
        let char_no = u32::from(fighter.char_no);
        if let Some((file, t)) = open(format!("{PPLUS_ROOT}/pf/menu/common/char_bust_tex/MenSelchrFaceB{char_no:02}0.brres")) {
            look("csp", &file, &t, Some(format!("MenSelchrFaceB.{:03}", char_no * 10 + 1 + slot)));
        }
        look("stc", &stock.0, &stock.1, Some(format!("InfStc.{:04}", fighter.picture(slot))));
        if let Some((file, t)) = open(format!("{PPLUS_ROOT}/pf/info/portrite/InfFace{:04}.brres", fighter.picture(slot))) {
            look("bp", &file, &t, None);
        }
        Pictures { roles }
    }

    fn uses(&self) -> impl Iterator<Item = usize> + '_ {
        self.roles.values().flat_map(|r| r.0.iter().copied())
    }
}

/// Of one fighter's costumes, those the pack is for (indices into `seen`): each that has a texture no
/// other has, then for what is left the one costume that has the most of it, or whose pictures (`named`) the
/// pack has. None when some of the fighter's textures are left that several costumes have alike: the pack
/// is for all of them, and stays one.
fn meant(seen: &[&Seen], named: &dyn Fn(usize) -> bool) -> Option<Vec<usize>> {
    let mut left: BTreeSet<usize> = seen.iter().flat_map(|s| s.uses.iter().copied()).collect();
    let mut out: Vec<usize> = Vec::new();
    for (i, s) in seen.iter().enumerate() {
        if s.uses.iter().any(|u| seen.iter().filter(|o| o.uses.contains(u)).count() == 1) {
            out.push(i);
        }
    }
    for &i in &out {
        left.retain(|u| !seen[i].uses.contains(u));
    }
    while !left.is_empty() {
        let has = |i: usize| seen[i].uses.intersection(&left).count();
        let most = (0..seen.len()).map(has).max()?;
        let mut best: Vec<usize> = (0..seen.len()).filter(|&i| has(i) == most).collect();
        if best.len() > 1 {
            best.retain(|&i| named(i));
        }
        let [one] = best[..] else { return None };
        left.retain(|u| !seen[one].uses.contains(u));
        out.push(one);
    }
    Some(out)
}

/// How much of `new` is another picture than `old` (of the same size), from 0 to 1: the 8x8 squares whose
/// average differs. A sharper copy of a picture has the same averages.
fn changed(old: &Image, new: &Image) -> f32 {
    let (w, h) = (old.width as usize, old.height as usize);
    let average = |img: &Image, x0: usize, y0: usize| -> [i32; 4] {
        let (mut sum, mut n) = ([0i32; 4], 0);
        for y in y0..(y0 + 8).min(h) {
            for p in img.rgba[(y * w + x0) * 4..(y * w + (x0 + 8).min(w)) * 4].as_chunks::<4>().0 {
                (0..3).for_each(|c| sum[c] += i32::from(p[c]) * i32::from(p[3]) / 255);
                sum[3] += i32::from(p[3]);
                n += 1;
            }
        }
        sum.map(|s| s / n)
    };
    let squares: Vec<(usize, usize)> = (0..h).step_by(8).flat_map(|y| (0..w).step_by(8).map(move |x| (x, y))).collect();
    let other = squares.iter().filter(|&&(x, y)| {
        let (a, b) = (average(old, x, y), average(new, x, y));
        (0..4).any(|c| (a[c] - b[c]).abs() > 24)
    });
    other.count() as f32 / squares.len() as f32
}

/// `img` as a texture of `format` can show it: one without an alpha of its own is compared without (the
/// grey ones decode with their grey as alpha, and packs have them opaque).
fn seen_as(format: u32, img: &Image) -> Image {
    let mut img = img.clone();
    if matches!(format, gx_format::I4 | gx_format::I8 | gx_format::RGB565) {
        img.rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
    }
    img
}

/// More of a texture changed than this: another costume, not the same one sharper.
const CHANGED: f32 = 0.04;

/// A picture kept sharp: its name for the skin's own texture, and the pack's file.
type Sharp = (String, PathBuf);

/// The names of a picture's files for a texture with these pixels and colours.
fn sharp_names(f: &PackFile, (w, h): (u32, u32), format: u32, pixels: &[u8], colours: Option<&[u8]>) -> Vec<Sharp> {
    let texture = XxHash64::oneshot(0, pixels);
    let palette = colours.and_then(|c| palette_hash(format, pixels, c)).map_or(String::new(), |p| format!("_{p:016x}"));
    let name = |level: Option<u32>, path: &Path| {
        let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        format!(
            "tex1_{w}x{h}{}_{texture:016x}{palette}_{format}{}{}.{ext}",
            if f.named.mips { "_m" } else { "" },
            if f.named.arb { "_arb" } else { "" },
            level.map_or(String::new(), |l| format!("_mip{l}")),
        )
    };
    let levels = f.levels.iter().map(|(l, p)| (name(Some(*l), p), p.clone()));
    std::iter::once((name(None, &f.path), f.path.clone())).chain(levels).collect()
}

/// `arc`'s textures painted with the pack's pictures; the pictures' names for the new ones. Err: why it
/// can't be done, or that it is no new costume.
fn paint(pack: &Pack, arc: &mut [u8], pictures: &mut dyn FnMut(usize) -> Result<Image, String>) -> Result<Vec<Sharp>, String> {
    let textures = costume_textures(arc);
    let mut writes: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    let mut kept: Vec<Range<usize>> = Vec::new();
    let mut painted: Vec<(&GameTexture, Vec<usize>)> = Vec::new();
    let mut most = 0f32;
    for t in &textures {
        let files = pack.of(t, arc);
        let Some(&first) = files.first() else {
            kept.extend(t.bytes());
            continue;
        };
        let img = pictures(first)?;
        let whole = scaled(&img, t.width, t.height);
        if let Some(old) = t.picture(arc) {
            most = most.max(changed(&seen_as(t.format, &old), &seen_as(t.format, &whole)));
        }
        writes.extend(t.painted(&img).ok_or_else(|| format!("{} is in a format the launcher can't write", t.name))?);
        painted.push((t, files));
    }
    if most <= CHANGED {
        return Err("its textures are the game's own, sharper".into());
    }
    // Textures may share pixels or colours: then they can't be painted apart.
    for (i, (at, data)) in writes.iter().enumerate() {
        if at.len() != data.len() || kept.iter().any(|k| meets(at, k)) || writes[..i].iter().any(|(a, d)| meets(at, a) && (a, d) != (at, data)) {
            return Err("its textures share their pixels with others".into());
        }
    }
    for (at, data) in writes {
        arc[at].copy_from_slice(&data);
    }
    let mut sharp = Vec::new();
    for (t, files) in painted {
        let colours = t.palette.as_ref().map(|p| &arc[p.data.clone()]);
        for i in files {
            sharp.extend(sharp_names(&pack.files[i], (t.width, t.height), t.format, &arc[t.first_level()], colours));
        }
    }
    Ok(sharp)
}

/// The names of a picture's files for the textures made of it (extra_slots.rs, online/pictures.rs).
fn picture_names(f: &PackFile, img: &Image, sizes: &[(u32, u32)]) -> Vec<Sharp> {
    let mut out = Vec::new();
    for &(w, h) in sizes {
        if let TextureSource::Indexed { indices, palette, .. } = img.pixels(w, h) {
            let colours: Vec<u8> = palette.iter().flat_map(|c| c.to_be_bytes()).collect();
            out.extend(sharp_names(f, (w, h), gx_format::C8, &indices, Some(&colours)));
        }
    }
    out
}

/// What a costume made of a pack has besides its file and pictures.
pub struct Painted {
    /// Its [`Found::path`].
    path: String,
    /// The pictures as they came, named for the skin's textures.
    sharp: Vec<Sharp>,
    /// The pack's files it is made of.
    used: BTreeSet<PathBuf>,
}

/// What a pack is.
#[derive(Default)]
pub struct Looked {
    pub skins: Vec<(Found, Painted)>,
    /// Why the textures of a costume stay in the pack, for the log.
    pub kept: Vec<String>,
}

fn read_picture(path: &Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let img = if bytes.starts_with(b"DDS ") { decode_dds(&bytes) } else { decode_png(&bytes) };
    img.map_err(|e| format!("{}: {e}", path.display()))
}

/// The costumes the pack in `dir` makes, painted into those of `card` (and of `disc`, for the ones
/// Project+ leaves to it).
pub fn look(dir: &Path, card: &Path, disc: Option<&DiscRead>) -> Looked {
    let mut out = Looked::default();
    let pack = Pack::read(dir);
    if pack.files.is_empty() || pack.files.len() > MAX_TEXTURES {
        return out;
    }
    let mut all = seen(&pack, card, disc, false);
    if disc.is_some() && all.iter().flat_map(|s| &s.uses).collect::<BTreeSet<_>>().len() < pack.files.len() {
        all.extend(seen(&pack, card, disc, true));
    }
    let Ok(vol) = Fat32Volume::open(card) else { return out };
    let stock = vol.read_file(&format!("{PPLUS_ROOT}/pf/menu/common/StockFaceTex.brres")).unwrap_or_default();
    let mut stock_textures = Vec::new();
    brres_textures(&stock, 0..stock.len(), &mut stock_textures);
    let stock = (stock, stock_textures);

    // The fighter with the most of the pack first: a plain texture that others happen to have is its own.
    let mut fighters: BTreeMap<u8, Vec<Seen>> = BTreeMap::new();
    for s in all {
        fighters.entry(s.fighter.kind).or_default().push(s);
    }
    let mut fighters: Vec<Vec<Seen>> = fighters.into_values().collect();
    let uses = |f: &[Seen]| f.iter().flat_map(|s| s.uses.iter().copied()).collect::<BTreeSet<_>>().len();
    fighters.sort_by_key(|f| std::cmp::Reverse(uses(f)));
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let mut chosen: Vec<(Seen, Pictures)> = Vec::new();
    for mut costumes in fighters {
        for s in &mut costumes {
            s.uses.retain(|u| !taken.contains(u));
        }
        costumes.retain(|s| !s.uses.is_empty());
        let Some(name) = costumes.first().map(|s| s.fighter.name) else { continue };
        let of = |s: &Seen| Pictures::of(&pack, &vol, &stock, s.fighter, s.slot);
        let Some(which) = meant(&costumes.iter().collect::<Vec<_>>(), &|i| !of(&costumes[i]).roles.is_empty()) else {
            let have: Vec<String> = costumes.iter().map(|s| format!("{:02} ({})", s.no, s.uses.len())).collect();
            out.kept.push(format!("{name}: several costumes have the same textures: {}", have.join(", ")));
            continue;
        };
        for (i, s) in costumes.into_iter().enumerate() {
            if which.contains(&i) {
                let pictures = of(&s);
                taken.extend(s.uses.iter().copied().chain(pictures.uses()));
                chosen.push((s, pictures));
            }
        }
    }
    if chosen.len() > MAX_SKINS {
        out.kept.push(format!("{} costumes: too many to be skins", chosen.len()));
        return out;
    }
    let made = on_some_cores(&chosen, |_, (s, p)| {
        let vol = Fat32Volume::open(card).map_err(|e| e.to_string())?;
        make(&pack, &vol, disc, s, p).map_err(|e| format!("Fit{}{:02}.pac: {e}", s.fighter.name, s.no))
    });
    for m in made {
        match m {
            Ok(skin) => out.skins.push(skin),
            Err(e) => out.kept.push(e),
        }
    }
    out
}

fn make(pack: &Pack, vol: &Fat32Volume, disc: Option<&DiscRead>, s: &Seen, p: &Pictures) -> Result<(Found, Painted), String> {
    let mut arc = costume_file(vol, disc, u32::from(s.fighter.kind), s.no, s.on_disc).ok_or("the game's costume can't be read")?;
    let mut read: HashMap<usize, Image> = HashMap::new();
    let mut picture = |i: usize| -> Result<Image, String> {
        if let Some(img) = read.get(&i) {
            return Ok(img.clone());
        }
        let img = read_picture(&pack.files[i].path)?;
        read.insert(i, img.clone());
        Ok(img)
    };
    // (Textures another costume of the pack has too count as this one's: s.uses is only what chose it.)
    let used_of = |arc: &[u8]| costume_textures(arc).iter().flat_map(|t| pack.of(t, arc)).collect::<BTreeSet<usize>>();
    let mut used = used_of(&arc);
    let mut sharp = paint(pack, &mut arc, &mut picture)?;
    let mut role = |name: &str, more: &[(u32, u32)]| -> Option<Image> {
        let (files, size) = p.roles.get(name)?;
        let img = picture(*files.first()?).ok()?;
        let mut sizes = more.to_vec();
        if !sizes.contains(size) {
            sizes.push(*size);
        }
        for &i in files {
            sharp.extend(picture_names(&pack.files[i], &img, &sizes));
            used.insert(i);
        }
        Some(img)
    };
    let csp = role("csp", &[pictures::CSP_SIZE]);
    let stc = role("stc", &[pictures::STC_SIZE]);
    let bp = role("bp", &[pictures::BP_SIZE]);
    let files = used.iter().map(|&i| &pack.files[i]).flat_map(|f| std::iter::once(&f.path).chain(f.levels.iter().map(|l| &l.1)));
    let path = format!("Fit{}{:02}.pac", s.fighter.name, s.no);
    let painted = Painted { path: path.clone(), used: files.cloned().collect(), sharp };
    Ok((Found { fighter: s.fighter, variant: format!("{:02}", s.no), path, pac: arc, melee: None, csp, stc, bp }, painted))
}

fn sharp_dir(user: &str, sha256: &str) -> PathBuf {
    let folder = crate::card_list::texture_folder(crate::library::PPLUS);
    Path::new(user).join("Load").join("Textures").join(folder).join(SHARP).join(sha256)
}

impl Painted {
    /// Puts the pictures as they came where the games read them, for the skin kept as `sha256`.
    fn keep_sharp(&self, user: &str, sha256: &str) -> Result<(), String> {
        let dir = sharp_dir(user, sha256);
        ppo_common::fs_stat::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (name, from) in &self.sharp {
            std::fs::copy(from, dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(())
    }
}

/// The sharp pictures of the skin kept as `sha256`: their names, where they are, and their sizes.
pub fn sharp_of(user: &str, sha256: &str) -> Vec<(String, PathBuf, u64)> {
    let files = std::fs::read_dir(sharp_dir(user, sha256)).into_iter().flatten().flatten();
    let mut out: Vec<_> = files.map(|f| (f.file_name().to_string_lossy().into_owned(), f.path(), f.metadata().map_or(0, |m| m.len()))).collect();
    out.retain(|f| texture_packs::is_texture(&f.0));
    out.sort();
    out
}

/// Keeps `files`, sharp pictures of a shared profile, for the skin kept as `sha256`.
pub fn keep_sharp_of(user: &str, sha256: &str, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    let dir = sharp_dir(user, sha256);
    for (name, bytes) in files.iter().filter(|(n, _)| texture_packs::is_texture(n) && !n.contains(['/', '\\', ':'])) {
        ppo_common::fs_stat::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(name), bytes)).map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// What became of a pack.
pub struct Added {
    /// The skins it made, turned on (a pack is, once imported).
    pub result: ImportResult,
    /// Textures are left in it.
    pub left: bool,
    /// [`Looked::kept`].
    pub kept: Vec<String>,
}

/// Adds the costumes of the pack in `dir` to the library, and takes their textures out of it; a pack with
/// none left goes. `user`: the netplay Dolphin's User folder.
pub fn add(lib: &mut Library, dir: &Path, name: &str, card: &Path, disc: Option<&DiscRead>, user: &str) -> Result<Added, String> {
    let looked = look(dir, card, disc);
    let mut out = Added { result: ImportResult::default(), left: true, kept: looked.kept };
    if looked.skins.is_empty() {
        return Ok(out);
    }
    let (found, painted): (Vec<Found>, Vec<Painted>) = looked.skins.into_iter().unzip();
    let had: BTreeSet<String> = lib.all().iter().map(|s| s.sha256.clone()).collect();
    let added = lib.add(found, Some(card), SkinSource::File, name)?;
    for r in added.refused {
        if let ImportRefusal::NotACostume { path, detail } = r {
            out.kept.push(format!("{path}: {detail}"));
        }
    }
    for skin in added.added {
        let Some(p) = painted.iter().find(|p| skin.origin.as_deref() == Some(p.path.as_str())) else { continue };
        let on = if skin.checks.usable() { p.keep_sharp(user, &skin.sha256).and_then(|()| lib.set_enabled(&skin.sha256, true)) } else { Err("it doesn't fit".into()) };
        if let Err(e) = on {
            // It stays what it was, a texture pack.
            out.kept.push(format!("{}: {e}", p.path));
            if !had.contains(&skin.sha256) {
                lib.remove(&skin.sha256)?;
            }
            continue;
        }
        for file in &p.used {
            let _ = std::fs::remove_file(file);
        }
        out.result.added.extend(lib.get(&skin.sha256).cloned());
    }
    // (The pictures of a skin that couldn't be turned on.)
    prune(user, lib);
    let mut left = Vec::new();
    collect(dir, &mut left);
    out.left = !left.is_empty();
    if !out.left {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(out)
}

/// Deletes the sharp pictures of skins no longer in the library.
pub fn prune(user: &str, lib: &Library) {
    let dir = sharp_dir(user, "");
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        if lib.get(&e.file_name().to_string_lossy()).is_none() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ppo_common::fs_stat::{exists, is_dir, is_file};
    use crate::brres_edit::{new_brres, NewTexture};
    use crate::import::encode_png;
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use skin_check::fixtures::{bones, costume};

    #[test]
    fn names_of_textures() {
        let n = |s: &str| parse_name(s);
        let (a, level) = n("tex1_32x32_942dd05448810911_b9abe82ae07f49fb_9").unwrap();
        assert_eq!((a.key, a.palette, a.mips, level), ((32, 32, 9, 0x942d_d054_4881_0911), Palette::Hash(0xb9ab_e82a_e07f_49fb), false, 0));
        let (b, level) = n("tex1_512x512_m_41addc02ebb3abb0_14_arb_mip2").unwrap();
        assert_eq!((b.key.2, b.palette, b.mips, b.arb, level), (14, Palette::None, true, true, 2));
        assert_eq!(n("tex1_128x160_8b2b46567441ee66_$_9").unwrap().0.palette, Palette::Any);
        for bad in ["tex1_128x160_$_28b9645f21a0f8a7_9", "tex1_8x8_aa_14", "readme", "tex1_8x8"] {
            assert_eq!(n(bad), None, "{bad}");
        }
    }

    /// A picture of 8x8 squares of these two colours.
    pub(crate) fn squares(size: u32, a: [u8; 3], b: [u8; 3]) -> Image {
        let px = |x: u32, y: u32| if (x * 8 / size + y * 8 / size).is_multiple_of(2) { a } else { b };
        Image { width: size, height: size, rgba: (0..size * size).flat_map(|i| { let c = px(i % size, i / size); [c[0], c[1], c[2], 255] }).collect() }
    }

    pub(crate) fn cmpr(name: &str, img: &Image) -> NewTexture {
        let data = encode(gx_format::CMPR, img).unwrap();
        NewTexture { name: name.into(), source: TextureSource::Pixels { format: gx_format::CMPR, width: img.width as u16, height: img.height as u16, data } }
    }

    fn c8(name: &str, img: &Image) -> NewTexture {
        NewTexture { name: name.into(), source: img.pixels(img.width, img.height) }
    }

    /// A costume with these textures.
    pub(crate) fn with(textures: &[NewTexture]) -> Vec<u8> {
        let mut arc = costume(&bones(3), 0);
        arc.resize(arc.len().div_ceil(0x20) * 0x20, 0);
        let brres = new_brres(textures).unwrap();
        let entries = read_u16be(&arc, 6).unwrap() + 1;
        arc[6..8].copy_from_slice(&entries.to_be_bytes());
        arc.extend([0, 3, 0, 9]);
        arc.extend((brres.len() as u32).to_be_bytes());
        arc.extend([0, 0, 0xFF, 0xFF]);
        arc.resize(arc.len() + 20, 0);
        arc.extend(brres);
        arc.resize(arc.len().div_ceil(0x20) * 0x20, 0);
        arc
    }

    /// The name a pack has for the texture `name` of a file.
    fn named(file: &[u8], textures: &[GameTexture], name: &str) -> String {
        let t = textures.iter().find(|t| t.name == name).unwrap();
        let f = PackFile { named: Named { key: (0, 0, 0, 0), mips: false, arb: false, palette: Palette::None }, path: "x.png".into(), levels: vec![] };
        let colours = t.palette.as_ref().map(|p| &file[p.data.clone()]);
        sharp_names(&f, (t.width, t.height), t.format, &file[t.first_level()], colours).remove(0).0
    }

    pub(crate) struct Rig {
        pub dir: PathBuf,
        pub card: PathBuf,
        pub user: String,
        lib: Library,
        /// The names of the second costume's textures, and its portrait's.
        pub names: BTreeMap<&'static str, String>,
    }

    const RED: [u8; 3] = [200, 20, 20];
    const BLUE: [u8; 3] = [20, 20, 200];
    const DARK: [u8; 3] = [10, 10, 10];

    /// Two Marios with a body and a hat of their own and the same eyes.
    pub(crate) fn rig(name: &str) -> Rig {
        let dir = temp_dir(name);
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        let mut masq = vec![0u8; 102];
        masq[..6].copy_from_slice(&[0, 0, 9, 6, 0x0c, 0]);
        vol.write_file("/Project+/pf/info/costumeslots/00.masq", &masq).unwrap();
        let look = |c: [u8; 3]| with(&[cmpr("Body", &squares(64, c, DARK)), cmpr("Eye", &squares(32, [255; 3], DARK)), c8("Hat", &squares(32, c, [250, 250, 0]))]);
        vol.write_file("/Project+/pf/fighter/mario/FitMario00.pac", &look(RED)).unwrap();
        let second = look(BLUE);
        vol.write_file("/Project+/pf/fighter/mario/FitMario06.pac", &second).unwrap();
        let face = |c: [u8; 3]| squares(64, c, DARK).resized(128, 160);
        let faces = new_brres(&[c8("MenSelchrFaceB.001", &face(RED)), c8("MenSelchrFaceB.002", &face(BLUE))]).unwrap();
        vol.write_file("/Project+/pf/menu/common/char_bust_tex/MenSelchrFaceB000.brres", &faces).unwrap();
        vol.close().unwrap();
        let mut in_faces = Vec::new();
        brres_textures(&faces, 0..faces.len(), &mut in_faces).unwrap();
        let of = |n: &'static str| (n, named(&second, &costume_textures(&second), n));
        let names = BTreeMap::from([of("Body"), of("Eye"), of("Hat"), ("Face", named(&faces, &in_faces, "MenSelchrFaceB.002"))]);
        let (user, lib) = (dir.join("User").to_string_lossy().into_owned(), Library::open(&dir.join("data")));
        Rig { dir, card, user, lib, names }
    }

    impl Rig {
        fn add(&mut self, files: &[(&str, &Image)]) -> (Added, PathBuf) {
            let dir = Path::new(&self.user).join("Load").join("Textures").join("RSBE01-pplus").join("Pack");
            ppo_common::fs_stat::create_dir_all(dir.join("sub")).unwrap();
            for (name, img) in files {
                std::fs::write(dir.join("sub").join(self.names.get(name).map_or(*name, String::as_str)), encode_png(img).unwrap()).unwrap();
            }
            (add(&mut self.lib, &dir, "Pack", &self.card, None, &self.user).unwrap(), dir)
        }
    }

    #[test]
    fn a_costumes_textures_become_a_skin_and_the_rest_stays() {
        let mut r = rig("texture-skins");
        let green = squares(128, [20, 200, 20], [240, 240, 240]);
        let hat = squares(32, [20, 200, 20], [0, 0, 0]);
        let other = "tex1_16x16_00000000000000aa_14.png";
        let (added, dir) = r.add(&[("Body", &green), ("Eye", &hat), ("Hat", &hat), ("Face", &green), (other, &hat)]);
        assert_eq!((added.result.added.len(), added.left, added.kept), (1, true, vec![]));
        let skin = &added.result.added[0];
        assert_eq!((skin.kind, skin.base_slot, skin.enabled, skin.checks.verdict, skin.name.as_str()), (0, 1, true, Some(crate::library::Verdict::Safe), "Pack"));
        assert!(skin.has_csp && !skin.has_stc);
        let left: Vec<String> = std::fs::read_dir(dir.join("sub")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, [other]);

        // The costume has the pack's pictures, and each sharp one the name of the skin's own texture.
        let arc = unpack(&std::fs::read(r.lib.pac_path(&skin.sha256)).unwrap()).unwrap();
        let textures = costume_textures(&arc);
        let sharp = sharp_dir(&r.user, &skin.sha256);
        for (name, want) in [("Body", scaled(&green, 64, 64)), ("Hat", hat.clone())] {
            let t = textures.iter().find(|t| t.name == name).unwrap();
            assert!(changed(&t.picture(&arc).unwrap(), &want) < 0.01, "{name}");
            let file = named(&arc, &textures, name);
            assert_ne!(file, r.names[name]);
            assert!(is_file(sharp.join(&file)), "{file}");
        }
        assert_eq!(std::fs::read(sharp.join(named(&arc, &textures, "Body"))).unwrap(), encode_png(&green).unwrap());

        // Not a pack of the player's in the list; gone with the skin.
        assert_eq!(crate::texture_packs::list(&r.user, true).iter().map(|p| p.name.clone()).collect::<Vec<_>>(), ["Pack"]);
        prune(&r.user, &r.lib);
        assert!(is_dir(&sharp));
        r.lib.remove(&skin.sha256.clone()).unwrap();
        prune(&r.user, &r.lib);
        assert!(!exists(&sharp));
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn a_pack_of_one_costume_alone_is_gone() {
        let mut r = rig("texture-skins-whole");
        let (added, dir) = r.add(&[("Hat", &squares(32, [250, 0, 250], DARK))]);
        assert_eq!((added.result.added.len(), added.left, exists(&dir)), (1, false, false));
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn what_is_no_costume_of_its_own_stays_a_pack() {
        let mut r = rig("texture-skins-stay");
        // The eyes both have; the body's own picture, sharper; a picture that can't be read.
        let (added, dir) = r.add(&[("Eye", &squares(32, [0, 200, 0], DARK))]);
        assert!(added.result.added.is_empty() && added.left && added.kept[0].contains("several costumes"), "{:?}", added.kept);
        std::fs::remove_dir_all(dir).unwrap();
        let (added, dir) = r.add(&[("Body", &squares(256, BLUE, DARK))]);
        assert!(added.result.added.is_empty() && added.left && added.kept[0].contains("sharper"), "{:?}", added.kept);
        std::fs::write(dir.join("sub").join(&r.names["Body"]), b"\x89PNG no").unwrap();
        let (added, dir) = r.add(&[]);
        assert!(added.result.added.is_empty() && added.left && is_file(dir.join("sub").join(&r.names["Body"])));
        assert!(r.lib.all().is_empty());
        let _ = std::fs::remove_dir_all(&r.dir);
    }

    #[test]
    fn which_costumes_a_pack_is_for() {
        let seen = |uses: &[&[usize]]| -> Vec<Seen> {
            uses.iter().enumerate().map(|(i, u)| Seen { fighter: &FIGHTERS[0], slot: i as u32, no: i as u32, on_disc: false, uses: u.iter().copied().collect() }).collect()
        };
        let of = |uses: &[&[usize]], pictured: &[usize]| {
            let seen = seen(uses);
            meant(&seen.iter().collect::<Vec<_>>(), &|i| pictured.contains(&i))
        };
        assert_eq!(of(&[&[1, 2, 3], &[3], &[3]], &[]), Some(vec![0]));
        assert_eq!(of(&[&[1, 3], &[2, 3], &[3]], &[]), Some(vec![0, 1])); // Two costumes, and what they share.
        assert_eq!(of(&[&[1, 2], &[1, 2], &[2]], &[]), None); // Alike: which one?
        assert_eq!(of(&[&[1, 2], &[1, 2], &[2]], &[1]), Some(vec![1])); // The one whose portrait it has.
        assert_eq!(of(&[&[1, 4], &[1, 4], &[2]], &[]), None); // Part of the fighter's stays: all of it.
        assert_eq!(of(&[&[1, 2], &[1, 3], &[2, 3], &[1, 2, 3]], &[]), Some(vec![3]));
    }
}
