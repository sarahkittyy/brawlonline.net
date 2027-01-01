//! What the stage select shows for the player's stages (docs/design/stages.md §6): a square icon and a wide picture,
//! which come with a mod, are drawn of the stage ([`crate::picture`]) or are the player's own. In `<userData>/stages/art/`.

use crate::check::stage_name;
use crate::fit::Read;
use crate::layouts::{self, Layout};
use crate::library::{write, For, Library, StageSkin};
use crate::picture;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::decode_tex0;
use ppo_brawl_assets::formats::container::find_textures;
use ppo_common::game_stages::game_stage_info;
use ppo_common::online_games::online_games;
use ppo_core::Scope;
use ppo_skins::extra_slots::Image;
use ppo_skins::import::{decode_png, encode_png, ArchiveFile};
use ppo_skins::portraits::part_of;
use ppo_skins::thumbnails::decode_jpeg;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

const LOG: Scope = Scope::new("stages/art");

/// The two pictures, twice as large as Project+'s stage select shows them: inside the icon's frame, and below the
/// banner's strips.
pub const ICON: (u32, u32) = (224, 192);
pub const WIDE: (u32, u32) = (624, 130);
const KINDS: [(&str, (u32, u32)); 2] = [("icon", ICON), ("wide", WIDE)];
/// Bumped when stages are drawn another way.
const DRAWN: u32 = 2;
/// The largest picture of the player's that is read.
const MAX_FILE: usize = 32 << 20;
/// The largest picture of a mod that can be one of the stage select's.
pub const MAX_INCLUDED: u64 = 1 << 20;

/// Project+'s banner: its strips (button, left, width) along the top, dark lines between them, and the picture itself
/// from row 47.
const BANNER: (u32, u32) = (312, 112);
const STRIPS: [(&str, u32, u32); 3] = [("L", 0, 76), ("R", 78, 156), ("Z", 236, 76)];
const STRIP: u32 = 44;
const BETWEEN: [u32; 2] = [76, 234];
/// Where a strip has its button's picture (width, height), and how many pixels that has at least.
const BUTTON: (u32, u32, usize) = (26, 22, 60);
const BELOW: u32 = 47;

/// Where a picture is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtFrom {
    /// The game's own.
    Game,
    /// The stage's mod.
    Included,
    /// Drawn of the stage.
    Auto,
    /// The player.
    Own,
}

/// What the player chose for a stage of theirs, or a layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub from: ArtFrom,
    /// The picture they gave last, by the start of its hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}

/// A stage's pictures as the page has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Art {
    pub from: ArtFrom,
    /// The files of each there is (icon, wide), but for the game's own.
    pub all: BTreeMap<&'static str, [String; 2]>,
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The middle of `img` that has the shape of `size`, in that size.
fn covering(img: &Image, size: (u32, u32)) -> Image {
    part_covering(img, (0, 0, img.width, img.height), size)
}

/// The same of the part (left, top, width, height) of it.
fn part_covering(img: &Image, (x, y, w, h): (u32, u32, u32, u32), size: (u32, u32)) -> Image {
    // (Cut out first: scaling mixes in what is beside it.)
    let row = |y: u32| &img.rgba[((y * img.width + x) * 4) as usize..][..(w * 4) as usize];
    let part = Image { width: w, height: h, rgba: (y..y + h).flat_map(row).copied().collect() };
    let scale = (w as f32 / size.0 as f32).min(h as f32 / size.1 as f32);
    let (cw, ch) = (size.0 as f32 * scale, size.1 as f32 * scale);
    let mut out = part_of(&part, ((w as f32 - cw) / 2.0, (h as f32 - ch) / 2.0, cw, ch), size);
    out.rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    out
}

/// The size of a PNG.
fn size_of(png: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    png.starts_with(b"\x89PNG").then_some(())?;
    Some((number(16)?, number(20)?))
}

fn is_icon(size: (u32, u32)) -> bool {
    matches!(size, (64, 56) | (128, 112))
}

fn is_wide(size: (u32, u32)) -> bool {
    matches!(size, BANNER | (176, 176))
}

/// Of `pictures`, the one of the stage file `stage`: the nearest in folders, then in name. With several stages in the
/// mod (`many`), only when no other is as near.
fn nearest<'a>(pictures: &[&'a ArchiveFile], stage: &str, many: bool) -> Option<&'a ArchiveFile> {
    let folders = |p: &str| p.rsplit_once('/').map(|(f, _)| f.split('/').map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
    let plain = |p: &str| p.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    let (at, name) = (folders(stage), plain(&stage_name(stage).unwrap_or_default()));
    let near = |p: &str| {
        let shared = folders(p).iter().zip(&at).take_while(|(a, b)| a == b).count();
        let own = plain(p.rsplit('/').next().unwrap_or(p).rsplit_once('.').map_or(p, |(n, _)| n));
        let own = own.strip_prefix("STG").unwrap_or(&own);
        (shared, own.bytes().zip(name.bytes()).take_while(|(a, b)| a == b).count())
    };
    let best = pictures.iter().map(|p| near(&p.path)).max()?;
    let mut of_these = pictures.iter().filter(|p| near(&p.path) == best);
    let first = of_these.next()?;
    (!many || of_these.next().is_none()).then_some(*first)
}

/// A mod's icon without its frame.
fn icon_of(img: &Image) -> Image {
    let edge = img.width / 16;
    part_covering(img, (edge, edge, img.width - 2 * edge, img.height - 2 * edge), ICON)
}

/// The picture of a mod's banner: below the strips on Project+'s kind, above the other layouts' on Project M's.
fn wide_of(img: &Image) -> Image {
    if (img.width, img.height) != BANNER {
        return part_covering(img, (0, 0, img.width, img.height * 7 / 10), WIDE);
    }
    let dark = |y: u32| img.rgba[(y * img.width * 4) as usize..][..(img.width * 4) as usize].chunks_exact(4).filter(|p| p[..3].iter().all(|c| *c < 40)).count() * 10 > img.width as usize * 9;
    let whole = !(44..47).any(dark);
    part_covering(img, if whole { (0, 0, img.width, img.height) } else { (0, BELOW, img.width, img.height - BELOW) }, WIDE)
}

/// What the mod with `stages` stage files has for the one at `stage`: its icon and its wide picture.
fn included(pictures: &[ArchiveFile], stages: usize, stage: &str) -> [Option<Image>; 2] {
    let of = |is: fn((u32, u32)) -> bool| {
        let all: Vec<&ArchiveFile> = pictures.iter().filter(|p| size_of(&p.data).is_some_and(is)).collect();
        decode_png(&nearest(&all, stage, stages > 1)?.data).ok()
    };
    [of(is_icon).map(|i| icon_of(&i)), of(is_wide).map(|w| wide_of(&w))]
}

/// Whether the file `path` of a mod may be a picture of the stage select's.
pub fn is_picture(path: &str) -> bool {
    path.len() > 4 && path.is_char_boundary(path.len() - 4) && path[path.len() - 4..].eq_ignore_ascii_case(".png")
}

impl Library {
    /// What the files of the pictures of `of`, one of the player's stages or a layout, start with, and [`Chosen`]'s key.
    fn art_key(&self, of: &str) -> String {
        if self.get(of).is_some() { of.to_owned() } else { format!("{}.{of}", self.build()) }
    }

    fn art_dir(&self) -> PathBuf {
        self.dir().join("art")
    }

    pub fn art_path(&self, file: &str) -> PathBuf {
        self.art_dir().join(file)
    }

    fn art_files(&self, of: &str, from: ArtFrom) -> Option<[String; 2]> {
        let key = self.art_key(of);
        let part = match from {
            ArtFrom::Game => return None,
            ArtFrom::Included => "included".to_owned(),
            ArtFrom::Auto => format!("auto{DRAWN}"),
            ArtFrom::Own => format!("own-{}", self.chosen(&key)?.own.as_ref()?),
        };
        Some(KINDS.map(|(kind, _)| format!("{key}-{part}-{kind}.png")))
    }

    /// The same, of those there are. What a mod has only one of is the one drawn of the stage, or the same.
    fn art_there(&self, of: &str, from: ArtFrom) -> Option<[String; 2]> {
        let there = |from| self.art_files(of, from).map(|f| f.map(|f| Some(f).filter(|f| ppo_common::fs_stat::is_file(self.art_path(f)))));
        match there(from)? {
            [Some(icon), Some(wide)] => Some([icon, wide]),
            [None, None] => None,
            _ if from != ArtFrom::Included => None,
            [icon, wide] => {
                let [drawn_icon, drawn_wide] = there(ArtFrom::Auto)?;
                Some([icon.clone().or(drawn_icon).or(wide.clone())?, wide.or(drawn_wide).or(icon)?])
            }
        }
    }

    /// The pictures of `of`, and which of them shows: the one chosen, else the game's own, by which the player knows the
    /// stage.
    pub fn art(&self, of: &str) -> Art {
        const ALL: [(&str, ArtFrom); 3] = [("included", ArtFrom::Included), ("auto", ArtFrom::Auto), ("own", ArtFrom::Own)];
        let there: Vec<_> = ALL.iter().filter_map(|&(name, from)| Some((name, from, self.art_there(of, from)?))).collect();
        let has = |from: ArtFrom| from == ArtFrom::Game || there.iter().any(|t| t.1 == from);
        let from = self.chosen(&self.art_key(of)).map(|c| c.from).filter(|f| has(*f)).unwrap_or(ArtFrom::Game);
        Art { from, all: there.into_iter().map(|(name, _, files)| (name, files)).collect() }
    }

    /// Whether what is chosen for `of` takes the picture drawn of it: itself, or for what its mod has only one of.
    pub(crate) fn shows_drawn(&self, of: &str) -> bool {
        self.chosen(&self.art_key(of)).is_some_and(|c| matches!(c.from, ArtFrom::Auto | ArtFrom::Included))
    }

    fn write_art(&self, of: &str, from: ArtFrom, pictures: &[Option<Image>; 2]) -> Result<(), String> {
        let files = self.art_files(of, from).ok_or("No such picture")?;
        files.iter().zip(pictures).try_for_each(|(file, img)| img.as_ref().map_or(Ok(()), |img| write(&self.art_path(file), &encode_png(img)?)))
    }

    /// Keeps the pictures the mod of `skin` has for it.
    pub(crate) fn keep_included(&self, skin: &StageSkin, path: &str, pictures: &[ArchiveFile], stages: usize) {
        if let Err(e) = self.write_art(&skin.sha256, ArtFrom::Included, &included(pictures, stages, path)) {
            LOG.warn(format!("{}: {e}", skin.name));
        }
    }

    /// Takes the pictures that the skin `sha` has in `other`.
    pub(crate) fn take_art(&self, other: &Library, sha: &str) {
        for file in [ArtFrom::Included, ArtFrom::Auto].into_iter().filter_map(|from| other.art_there(sha, from)).flatten() {
            if let Err(e) = std::fs::read(other.art_path(&file)).map_err(|e| e.to_string()).and_then(|b| write(&self.art_path(&file), &b)) {
                LOG.warn(format!("{file}: {e}"));
            }
        }
    }

    pub(crate) fn remove_art(&self, sha: &str) {
        for f in std::fs::read_dir(self.art_dir()).into_iter().flatten().flatten() {
            if f.file_name().to_string_lossy().starts_with(sha) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }

    /// Draws `of` when that wasn't tried yet. `stock`: the file of a layout and what it hides.
    pub fn draw_art(&self, of: &str, stock: impl FnOnce() -> Result<(Vec<u8>, Option<(i16, i16)>), String>) {
        let Some(files) = self.art_files(of, ArtFrom::Auto) else { return };
        let failed = self.art_path(&files[0].replace("-icon.png", ".none"));
        if ppo_common::fs_stat::exists(&failed) || self.art_there(of, ArtFrom::Auto).is_some() {
            return;
        }
        let read = if self.get(of).is_some() { std::fs::read(self.path(of)).map(|b| (b, None)).map_err(|e| e.to_string()) } else { stock() };
        let made = read.and_then(|(bytes, hides)| {
            let drawn = picture::drawn(&Read::new(&bytes).ok_or("It can't be read.")?, hides, &[ICON, WIDE])?;
            self.write_art(of, ArtFrom::Auto, &<[Image; 2]>::try_from(drawn).map_err(|_| "No picture")?.map(Some))
        });
        if let Err(e) = made {
            LOG.info(format!("No picture of {of}: {e}"));
            let _ = write(&failed, b"");
        }
    }

    pub fn choose_art(&mut self, of: &str, from: ArtFrom) -> Result<(), String> {
        let key = self.art_key(of);
        let own = self.chosen(&key).and_then(|c| c.own.clone());
        self.set_chosen(key, Chosen { from, own });
        self.save()
    }

    /// Gives `of` the player's picture `file` (PNG or JPEG).
    pub fn upload_art(&mut self, of: &str, file: &[u8]) -> Result<(), String> {
        if file.len() > MAX_FILE {
            return Err("The picture is too large.".into());
        }
        let img = if file.starts_with(&[0xFF, 0xD8]) { decode_jpeg(file) } else { decode_png(file) };
        let img = img.map_err(|_| "This is not a PNG or JPEG picture.")?;
        let size = (img.width, img.height);
        // (One made for the stage select is taken as a mod's is.)
        let pictures = if is_icon(size) {
            [icon_of(&img), covering(&icon_of(&img), WIDE)]
        } else if size == BANNER {
            [covering(&wide_of(&img), ICON), wide_of(&img)]
        } else {
            [covering(&img, ICON), covering(&img, WIDE)]
        };
        // (The one before stays: another profile may show it. `prune_own_art` drops those that none does.)
        self.set_chosen(self.art_key(of), Chosen { from: ArtFrom::Own, own: Some(hash(file)) });
        self.write_art(of, ArtFrom::Own, &pictures.map(Some))?;
        self.save()
    }

    /// Keeps `pictures` (the icon and the wide one, PNGs of their sizes) as the player's own of `of`; answers what chooses
    /// them.
    pub(crate) fn keep_own_art(&self, of: &str, pictures: [Vec<u8>; 2]) -> Result<Chosen, String> {
        let own = hash(&pictures.concat());
        let key = self.art_key(of);
        for ((kind, size), png) in KINDS.iter().zip(pictures) {
            let img = decode_png(&png).ok().filter(|i| (i.width, i.height) == *size).ok_or("This is not a PNG or JPEG picture.")?;
            write(&self.art_path(&format!("{key}-own-{own}-{kind}.png")), &encode_png(&img)?)?;
        }
        Ok(Chosen { from: ArtFrom::Own, own: Some(own) })
    }

    /// The pictures `chosen` for `of` are, when they are the player's own (icon, wide).
    pub fn own_art(&self, key: &str, chosen: &Chosen) -> Option<[Vec<u8>; 2]> {
        let own = chosen.own.as_ref().filter(|_| chosen.from == ArtFrom::Own)?;
        let read = |kind: &str| std::fs::read(self.art_path(&format!("{key}-own-{own}-{kind}.png"))).ok();
        Some([read(KINDS[0].0)?, read(KINDS[1].0)?])
    }

    /// The layouts whose pictures on the stage select may be others than the game's, each with what they are of.
    fn art_places(&self, for_: For) -> BTreeMap<&str, &str> {
        let chosen = self.chosen_layouts().map(|l| (l, l));
        let skins = self.on().iter().filter(|(_, sha)| self.get(sha).is_some_and(|s| for_ == For::Offline || s.checks.online())).map(|(l, sha)| (l.as_str(), sha.as_str()));
        chosen.chain(skins).collect()
    }

    /// Changes when what [`Library::stage_select`] gives may.
    pub fn art_stamp(&self) -> String {
        let shown = |(layout, of): (&str, &str)| {
            let art = self.art(of);
            let files = self.art_there(of, art.from)?;
            Some(format!("{layout}{}", files[0]))
        };
        let all: String = self.art_places(For::Offline).into_iter().filter_map(shown).collect();
        if all.is_empty() { all } else { hash(all.as_bytes()) }
    }

    /// The textures of the stage select that show the pictures, by name, each whole as the game has it.
    pub fn stage_select(&self, vol: &Fat32Volume, root: &str, for_: For) -> Result<Vec<(String, Image)>, String> {
        let places = self.art_places(for_);
        if places.is_empty() {
            return Ok(Vec::new());
        }
        let all = layouts::read(vol, root)?;
        let mut wanted: Vec<(&Layout, [Image; 2])> = Vec::new();
        for l in &all {
            let Some(files) = places.get(l.id.as_str()).and_then(|of| self.art_there(of, self.art(of).from)) else { continue };
            let read = |f: &String| decode_png(&std::fs::read(self.art_path(f)).map_err(|e| e.to_string())?);
            wanted.push((l, [read(&files[0])?, read(&files[1])?]));
        }
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        // (A build whose card has no stage select of its own keeps the disc's.)
        let Ok(pac) = vol.read_file(&format!("{root}/{STAGE_SELECT}")) else { return Ok(Vec::new()) };
        let (icons, banners) = (Sheet::read(&pac, "MenSelmapIcon.")?, Sheet::read(&pac, "MenSelmapPrevbase.")?);
        let game = online_games().iter().find(|g| g.catalog_id.as_deref() == Some(self.build())).map_or(self.build(), |g| &g.id);
        let mut out: BTreeMap<String, Image> = BTreeMap::new();
        for (l, [icon, wide]) in &wanted {
            let Some(number) = game_stage_info(game, l.stage).map(|s| s.icon) else { continue };
            let mut put = |sheet: &Sheet, at: Option<(u32, u32, u32, u32)>| {
                if let Some((name, size, own)) = sheet.find(number) {
                    let img = out.entry(name.clone()).or_insert_with(|| own.clone());
                    let at = at.unwrap_or_else(|| sheet.inside(*size));
                    sheet.paint(img, at, *size, if at.2 < at.3 * 2 { icon } else { wide });
                }
            };
            let banner = banners.find(number).filter(|(_, size, _)| *size == BANNER);
            if l.keys.iter().any(String::is_empty) {
                put(&icons, None);
                put(&banners, banner.map(|_| (0, BELOW, BANNER.0, BANNER.1 - BELOW)));
            }
            // (Some builds' banners have other strips: those stay.)
            let strips = banner.is_some_and(|(_, _, own)| has_strips(own));
            for (_, x, w) in STRIPS.iter().filter(|(key, x, _)| strips && banners.has_button(*x) && l.keys.iter().any(|k| k == key)) {
                put(&banners, Some((*x, 0, *w, STRIP)));
            }
        }
        Ok(out.into_iter().collect())
    }
}

/// The stage select's file, under a build's folder.
pub const STAGE_SELECT: &str = "menu2/sc_selmap.pac";

type Size = (u32, u32);

/// The textures of one kind, a stage each, and what all of one size have alike: the frame and the buttons on them.
struct Sheet {
    all: BTreeMap<u32, (String, Size, Image)>,
    alike: Vec<(Size, Vec<bool>)>,
}

impl Sheet {
    fn read(pac: &[u8], prefix: &str) -> Result<Sheet, String> {
        let mut all = BTreeMap::new();
        for t in find_textures(pac).map_err(|e| e.to_string())? {
            let Some(number) = t.tex.name.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok()).filter(|n| !all.contains_key(n)) else { continue };
            if let Ok(img) = decode_tex0(&t.tex, t.palette.as_ref()) {
                let size = (img.width, img.height);
                all.insert(number, (t.tex.name.clone(), size, Image { width: img.width, height: img.height, rgba: img.rgba }));
            }
        }
        let sizes: HashSet<Size> = all.values().map(|t| t.1).filter(|s| s.0 > 16 && s.1 > 16).collect();
        let alike = sizes.into_iter().map(|s| (s, alike(&all.values().filter(|t| t.1 == s).map(|t| &t.2).collect::<Vec<_>>()))).collect();
        Ok(Sheet { all, alike })
    }

    fn find(&self, number: u32) -> Option<&(String, Size, Image)> {
        self.all.get(&number).filter(|t| t.1 .0 > 16 && t.1 .1 > 16)
    }

    fn frame(&self, size: Size) -> &[bool] {
        self.alike.iter().find(|a| a.0 == size).map_or(&[], |a| &a.1)
    }

    /// The part inside the frame (left, top, width, height).
    fn inside(&self, size: Size) -> (u32, u32, u32, u32) {
        let own = || self.frame(size).iter().enumerate().filter(|(_, alike)| !**alike).map(|(i, _)| (i as u32 % size.0, i as u32 / size.0));
        let range = |of: fn((u32, u32)) -> u32| Some((own().map(of).min()?, own().map(of).max()?));
        match (range(|p| p.0), range(|p| p.1)) {
            (Some((left, right)), Some((top, bottom))) => (left, top, right - left + 1, bottom - top + 1),
            _ => (0, 0, size.0, size.1),
        }
    }

    /// Whether the picture of a button in the strip from `x` is known, so that nothing is painted over it.
    fn has_button(&self, x: u32) -> bool {
        let frame = self.frame(BANNER);
        let at = (1..BUTTON.1).flat_map(|y| (x + 2..x + BUTTON.0).map(move |x| (y * BANNER.0 + x) as usize));
        at.filter(|p| frame.get(*p).is_some_and(|f| *f)).count() >= BUTTON.2
    }

    /// `art` in the place `at` of `img`, under what all have alike.
    fn paint(&self, img: &mut Image, at: (u32, u32, u32, u32), size: Size, art: &Image) {
        let (frame, art) = (self.frame(size), covering(art, (at.2, at.3)));
        for y in 0..at.3 {
            for x in 0..at.2 {
                let to = ((y + at.1) * size.0 + x + at.0) as usize;
                if !frame.get(to).is_some_and(|f| *f) {
                    img.rgba[to * 4..to * 4 + 4].copy_from_slice(&art.rgba[((y * at.2 + x) * 4) as usize..][..4]);
                }
            }
        }
    }
}

/// Whether the banner `img` has Project+'s strips: the dark lines between them.
fn has_strips(img: &Image) -> bool {
    let dark = |x: u32, y: u32| img.rgba[((y * img.width + x) * 4) as usize..][..3].iter().all(|c| *c < 48);
    BETWEEN.iter().all(|&x| (4..STRIP - 4).filter(|y| dark(x, *y)).count() as u32 * 10 >= (STRIP - 8) * 9)
}

/// The pixels that are nearly the same in most of `all`, which have one size.
fn alike(all: &[&Image]) -> Vec<bool> {
    /// (As many as show it: two of one picture don't.)
    const FEWEST: usize = 6;
    const MOST: usize = 24;
    const NEAR: u8 = 14;
    let all = &all[..all.len().min(MOST)];
    let pixels = all.first().map_or(0, |i| i.rgba.len() / 4);
    if all.len() < FEWEST {
        return vec![false; pixels];
    }
    let mut row = vec![0u8; all.len()];
    let mut far = vec![0u8; all.len()];
    (0..pixels)
        .map(|p| {
            far.fill(0);
            for c in 0..4 {
                row.iter_mut().zip(all).for_each(|(r, i)| *r = i.rgba[p * 4 + c]);
                let mut sorted = row.clone();
                let middle = *sorted.select_nth_unstable(all.len() / 2).1;
                far.iter_mut().zip(&row).for_each(|(f, v)| *f = (*f).max(v.abs_diff(middle)));
            }
            far.iter().filter(|f| **f < NEAR).count() * 5 >= all.len() * 4
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::Stock;
    use crate::library::From;
    use crate::made_up::{card, simple, stage, temp_dir};
    use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
    use ppo_skins::brres_edit::{new_brres, NewTexture};
    use ppo_skins::library::{SkinSource, PPLUS};
    use std::path::Path;

    const ROOT: &str = "/Project+/pf";
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn plain((w, h): Size, c: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: c.repeat((w * h) as usize) }
    }

    fn png(size: Size, c: [u8; 4]) -> Vec<u8> {
        encode_png(&plain(size, c)).unwrap()
    }

    fn at(img: &Image, x: u32, y: u32) -> [u8; 4] {
        img.rgba[((y * img.width + x) * 4) as usize..][..4].try_into().unwrap()
    }

    fn near(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
    }

    fn picture(path: &str, size: Size) -> ArchiveFile {
        ArchiveFile { path: path.into(), data: png(size, RED) }
    }

    /// An icon and a banner of the stage `n` in the game's shape: a white frame, dark lines and buttons on a colour.
    fn own(n: u32) -> [Image; 2] {
        let c = [(n * 37 % 200) as u8 + 30, (n * 91 % 200) as u8 + 30, (n * 53 % 200) as u8 + 30, 255];
        let (mut icon, mut wide) = (plain((128, 112), c), plain(BANNER, c));
        let set = |img: &mut Image, x: u32, y: u32, c: [u8; 4]| {
            let to = ((y * img.width + x) * 4) as usize;
            img.rgba[to..to + 4].copy_from_slice(&c);
        };
        for (x, y) in (0..112).flat_map(|y| (0..128).map(move |x| (x, y))).filter(|(x, y)| !(8..120).contains(x) || !(8..104).contains(y)) {
            set(&mut icon, x, y, [255; 4]);
        }
        for (x, y) in (0..BELOW).flat_map(|y| (0..BANNER.0).map(move |x| (x, y))) {
            if y >= STRIP || BETWEEN.iter().any(|b| (*b..b + 2).contains(&x)) {
                set(&mut wide, x, y, [0, 0, 0, 255]);
            } else if STRIPS.iter().any(|s| (s.1 + 2..s.1 + 20).contains(&x)) && (2..18).contains(&y) {
                set(&mut wide, x, y, [250, 250, 250, 255]);
            }
        }
        [icon, wide]
    }

    /// [`card`] with a stage select of eight stages.
    fn with_stage_select(dir: &Path) -> std::path::PathBuf {
        let card = card(dir);
        let one = |n: u32| {
            let [icon, wide] = own(n);
            let texture = |name: String, img: Image| NewTexture { name, source: img.pixels(img.width, img.height) };
            [texture(format!("MenSelmapIcon.{n:02}"), icon), texture(format!("MenSelmapPrevbase.{n:02}"), wide)]
        };
        let textures = new_brres(&(1..9).flat_map(one).collect::<Vec<_>>()).unwrap();
        let pac = build_arc("sc_selmap_en", &[ArcBuildFile { r#type: 1, file_index: 80, data: &textures }]);
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file(&format!("{ROOT}/{STAGE_SELECT}"), &pac).unwrap();
        vol.close().unwrap();
        card
    }

    fn file(path: &str) -> ArchiveFile {
        ArchiveFile { path: path.into(), data: stage(simple(60.0, 20.0, 2, path)) }
    }

    fn from() -> From {
        From { name: "Mod".into(), author: None, source: SkinSource::File, picture: None }
    }

    #[test]
    fn a_mods_pictures_are_found_by_their_size_and_place() {
        let pictures = [
            picture("Red/shot.png", (1920, 1080)),
            picture("Red/icon.png", (64, 56)),
            picture("Blue/icon.png", (128, 112)),
            picture("Blue/wide.png", BANNER),
        ];
        let found = |stages: usize, path: &str| included(&pictures, stages, path).map(|i| i.map(|i| (i.width, i.height)));
        assert_eq!(found(2, "Red/STGFIELD.pac"), [Some(ICON), Some(WIDE)]);
        assert_eq!(found(2, "Blue/STGFIELD.pac"), [Some(ICON), Some(WIDE)]);
        // As near as another: only a mod of one stage takes the first.
        let all: Vec<&ArchiveFile> = pictures[1..3].iter().collect();
        assert_eq!(nearest(&all, "STGFIELD.pac", true).map(|p| &p.path), None);
        assert_eq!(nearest(&all, "STGFIELD.pac", false).map(|p| p.path.as_str()), Some("Red/icon.png"));
        // In one folder, by its name.
        let named = [picture("a/Dream Land.png", (64, 56)), picture("a/Final.png", (64, 56))];
        let all: Vec<&ArchiveFile> = named.iter().collect();
        assert_eq!(nearest(&all, "a/STGDREAMLAND_R.pac", true).map(|p| p.path.as_str()), Some("a/Dream Land.png"));
        assert_eq!(included(&[ArchiveFile { path: "a.png".into(), data: b"no picture".to_vec() }], 1, "STGA.pac").map(|i| i.is_some()), [false, false]);
        assert!(crate::check::wanted("a/B.PNG", 5) && !crate::check::wanted("a/b.png", MAX_INCLUDED + 1) && !crate::check::wanted("a/b.jpg", 5));
    }

    #[test]
    fn a_banner_gives_the_picture_below_its_strips() {
        let mut img = plain(BANNER, RED);
        img.rgba[..(BANNER.0 * BELOW * 4) as usize].as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
        assert!(at(&wide_of(&img), 300, 0) == RED);
        // One without strips is taken whole, and an icon without its frame.
        assert_eq!(at(&wide_of(&plain(BANNER, BLUE)), 0, 0), BLUE);
        let icon = icon_of(&own(3)[0]);
        assert_eq!(((icon.width, icon.height), at(&icon, 0, 0)), (ICON, at(&own(3)[0], 50, 50)));
    }

    #[test]
    fn the_stage_select_shows_what_is_chosen_inside_the_games_frame() {
        let dir = temp_dir("art");
        let card = with_stage_select(&dir);
        let stock = Stock::read(&card, ROOT).unwrap();
        let vol = layouts::open(&card).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        assert!(lib.stage_select(&vol, ROOT, For::Offline).unwrap().is_empty() && lib.art_stamp().is_empty());
        let added = lib.add(&stock, vec![file("Mod/STGFIELD.pac"), picture("Mod/icon.png", (64, 56)), picture("Mod/wide.png", BANNER)], &from(), &|_, _| {}).unwrap().added;
        let sha = added[0].sha256.clone();
        lib.turn(&sha, "Field", true).unwrap();
        let shown = |lib: &Library| lib.stage_select(&vol, ROOT, For::Online).unwrap().into_iter().collect::<BTreeMap<_, _>>();
        // The game's own stay until the player picks another, though the mod has some.
        let art = lib.art(&sha);
        assert_eq!((added.len(), art.from, art.all.contains_key("included")), (1, ArtFrom::Game, true));
        assert!(shown(&lib).is_empty() && lib.art_stamp().is_empty() && !lib.shows_drawn(&sha));
        lib.choose_art(&sha, ArtFrom::Included).unwrap();
        assert!(lib.shows_drawn(&sha));

        // Field is stage 1, whose icon is 1; its files are under R too.
        let now = shown(&lib);
        assert_eq!(now.keys().map(String::as_str).collect::<Vec<_>>(), ["MenSelmapIcon.01", "MenSelmapPrevbase.01"]);
        let (icon, wide) = (&now["MenSelmapIcon.01"], &now["MenSelmapPrevbase.01"]);
        let game = at(&own(1)[1], 50, 30);
        assert!(near(at(icon, 2, 2), [255; 4]) && near(at(icon, 64, 56), RED), "{:?} {:?}", at(icon, 2, 2), at(icon, 64, 56));
        assert!(near(at(wide, 100, 80), RED) && near(at(wide, 150, 30), RED));
        assert!(near(at(wide, 50, 30), game) && near(at(wide, 300, 30), game));
        assert!(near(at(wide, 85, 8), [250, 250, 250, 255]) && near(at(wide, 76, 20), [0, 0, 0, 255]));

        // The player's own instead, then the game's.
        let before = lib.art_stamp();
        lib.upload_art(&sha, &png((400, 300), BLUE)).unwrap();
        assert!(lib.art_stamp() != before && lib.art(&sha).from == ArtFrom::Own);
        assert!(near(at(&shown(&lib)["MenSelmapIcon.01"], 64, 56), BLUE));
        let first = lib.art(&sha).all["own"].clone();
        let profile = lib.choices();
        lib.upload_art(&sha, &png((300, 300), BLUE)).unwrap();
        // (The first is kept until no profile has it.)
        let has = |c: &crate::library::choices::StageChoices| {
            lib.prune_own_art(std::iter::once(c));
            lib.art_path(&first[0]).exists()
        };
        assert!(has(&profile) && !has(&Default::default()));
        assert!(lib.upload_art(&sha, b"no picture").is_err());
        lib.choose_art(&sha, ArtFrom::Game).unwrap();
        assert!(shown(&lib).is_empty());
        // It is so after a restart, and the pictures are still there to be picked.
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        assert_eq!((lib.art(&sha).from, lib.art(&sha).all.keys().copied().collect::<Vec<_>>()), (ArtFrom::Game, vec!["included", "own"]));
        // A stage of the game's own, behind L; a skin on it goes before.
        lib.turn(&sha, "Field", false).unwrap();
        lib.upload_art("Field_L", &png((400, 300), BLUE)).unwrap();
        let now = shown(&lib);
        assert_eq!(now.len(), 1);
        assert!(near(at(&now["MenSelmapPrevbase.01"], 50, 30), BLUE) && near(at(&now["MenSelmapPrevbase.01"], 100, 80), game));
        // Another build has its own.
        assert!(Library::open(&dir.join("lib"), "vbrawl").art_stamp().is_empty());

        // A skin takes its pictures along to another library, and away when it goes.
        let mut other = Library::open(&dir.join("other"), PPLUS);
        other.take(&lib, None).unwrap();
        assert!(other.art(&sha).all.contains_key("included"));
        lib.remove(&sha).unwrap();
        let left: Vec<_> = std::fs::read_dir(dir.join("lib/art")).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(&sha)).collect();
        assert!(left.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stage_that_shows_nothing_is_drawn_once() {
        let dir = temp_dir("drawn");
        let stock = Stock::read(&card(&dir), ROOT).unwrap();
        let mut lib = Library::open(&dir.join("lib"), PPLUS);
        let sha = lib.add(&stock, vec![file("STGFIELD.pac")], &from(), &|_, _| {}).unwrap().added[0].sha256.clone();
        assert_eq!(lib.art(&sha), Art { from: ArtFrom::Game, all: BTreeMap::new() });
        lib.draw_art("Field", || Err("It can't be read.".into()));
        lib.draw_art("Field", || panic!("again"));
        // Its pictures as they were drawn.
        let files = lib.art_files(&sha, ArtFrom::Auto).unwrap();
        files.iter().zip([ICON, WIDE]).for_each(|(f, size)| write(&lib.art_path(f), &png(size, RED)).unwrap());
        assert_eq!(lib.art(&sha).from, ArtFrom::Game);
        lib.choose_art(&sha, ArtFrom::Auto).unwrap();
        assert_eq!(lib.art(&sha).from, ArtFrom::Auto);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
