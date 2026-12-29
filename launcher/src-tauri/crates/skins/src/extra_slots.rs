//! A player's own skins as extra CSS slots of Project+ (docs/design/skins-library.md §3).
//!
//! Masquerade's list of a fighter (`pf/info/costumeslots/<cosmetic>.masq`, read into RAM at boot)
//! takes up to 50 slots; P+ 3.2.1's use 15-18. Each enabled skin gets a slot after the card's own
//! (so scrolling the CSS's costumes reaches it after the build's) and a file number the card has no
//! file for. The card is never written: everything here goes into the Play Dolphin's SD card overlay
//! (card_overlay.rs) as the files the game reads:
//!
//! - the longer `.masq` (the new pair: the base slot's team colour, the file number),
//! - `Fit<Name><NN>.pac`, the skin,
//! - the files that follow a costume's number: the partner's costume (Sheik for Zelda and back, Zero
//!   Suit Samus, Wario-Man, Giga Bowser) and, for a Kirby skin, Kirby's copy hats that go by Kirby's
//!   costume ([`kirby_hats`]), copied from the base slot's (the game waits for good on a file it can't
//!   open),
//! - the CSS portrait (`MenSelchrFaceB.<CharNo*10+1+slot>` added to the fighter's portrait file),
//!   the battle portrait (`info/portrite/InfFace<CharNo*50+slot+1>.brres`) and the stock icon
//!   (`InfStc.<CharNo*50+slot+1>` added to `menu/common/StockFaceTex.brres`): the skin's own when
//!   it came with them, else the base slot's.

use crate::brres_edit::{add_textures, encode_indexed, new_brres, NewTexture, TextureSource};
use crate::card_overlay::CardFile;
use crate::costume_slots::{costume_file_path, masq_path, max_slots, MAX_SLOTS};
use crate::fighters::{by_kind, candidate_numbers, Fighter, FIGHTERS, GAME_WATCH};
use crate::library::MAX_SKINS_ON;
use crate::pack::DiscRead;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Project+'s folder on its card.
pub const PPLUS_ROOT: &str = "/Project+";
const MASQ_END: u8 = 0x0C;
const MASQ_BYTES: usize = 102;

/// A fighter as the card has it.
#[derive(Debug, Clone)]
pub struct CardFighter {
    pub kind: u32,
    /// Masquerade's list: (team colour, file number) per CSS slot.
    pub list: Vec<(u8, u8)>,
    /// File numbers taken (the list's, the card's numbered files of the fighter and its partners).
    pub used: BTreeSet<u32>,
}

fn file_names(vol: &Fat32Volume, folder: &str) -> Vec<String> {
    match vol.lookup(folder) {
        Ok(Some(e)) if e.is_directory => vol
            .list_dir(e.first_cluster)
            .map(|v| {
                v.into_iter()
                    .filter(|e| !e.is_directory)
                    .map(|e| e.name)
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `Fit<prefix>NN.pac` among `names` (case as the card has it): (NN, name).
fn numbered(names: &[String], prefix: &str) -> Vec<(u32, String)> {
    let want = format!("fit{}", prefix.to_lowercase());
    let mut out: Vec<(u32, String)> = names
        .iter()
        .filter_map(|n| {
            let low = n.to_lowercase();
            let rest = low.strip_prefix(&want)?.strip_suffix(".pac")?;
            if rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_digit()) {
                Some((rest.parse().ok()?, n.clone()))
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out
}

fn fighter_dir(root: &str, folder: &str) -> String {
    format!("{root}/pf/fighter/{folder}")
}

/// Reads a fighter's list and taken numbers off the card.
pub fn read_fighter(vol: &Fat32Volume, root: &str, kind: u32) -> Result<CardFighter, String> {
    let f = by_kind(kind).ok_or("Unknown fighter")?;
    let masq = masq_path(root, kind).ok_or("Unknown fighter")?;
    let data = vol
        .read_file(&masq)
        .map_err(|e| format!("Could not read {masq}: {e}"))?;
    let list: Vec<(u8, u8)> = data
        .as_chunks::<2>()
        .0
        .iter()
        .take_while(|p| p[0] != MASQ_END)
        .map(|p| (p[0], p[1]))
        .take(MAX_SLOTS)
        .collect();
    let mut used: BTreeSet<u32> = list.iter().map(|p| u32::from(p.1)).collect();
    used.extend(
        numbered(&file_names(vol, &fighter_dir(root, f.folder)), f.name)
            .into_iter()
            .map(|n| n.0),
    );
    for (folder, name) in f.partners {
        used.extend(
            numbered(&file_names(vol, &fighter_dir(root, folder)), name)
                .into_iter()
                .map(|n| n.0),
        );
    }
    if f.kind == GAME_WATCH {
        // A number stands for its range's model file (costume_slots.rs).
        let taken: BTreeSet<u32> = used.iter().map(|&n| gw_range(n)).collect();
        used = taken.iter().flat_map(|&r| gw_numbers(r)).collect();
    }
    Ok(CardFighter { kind, list, used })
}

fn gw_range(n: u32) -> u32 {
    match n {
        0..=19 => 0,
        20..=29 => 1,
        30..=39 => 2,
        _ => 3,
    }
}

fn gw_numbers(range: u32) -> Vec<u32> {
    match range {
        0 => (0..=19).collect(),
        1 => (20..=29).collect(),
        2 => (30..=39).collect(),
        _ => (40..=99).collect(),
    }
}

/// A skin to place: which fighter, which of its card slots it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRequest {
    pub sha256: String,
    pub kind: u32,
    pub base_slot: u32,
}

/// Where a skin goes on this card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub sha256: String,
    pub kind: u32,
    /// The CSS slot.
    pub slot: u32,
    /// The base slot (clamped to the card's list).
    pub base_slot: u32,
    /// The base slot's file number.
    pub base_no: u32,
    pub file_no: u32,
    pub colour: u8,
}

/// Why a skin got no slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceError {
    /// The fighter is not on this card (or its list did not read).
    NoFighter,
    /// The fighter's slots ([`max_slots`]), its free file numbers, or the game's [`MAX_SKINS_ON`] are used up.
    Full,
}

/// The folders of a fighter's files that go by the costume's number: its own and its partners'.
fn folders_of(kind: u32) -> impl Iterator<Item = &'static str> {
    by_kind(kind).into_iter().flat_map(|f| std::iter::once(f.folder).chain(f.partners.iter().map(|p| p.0)))
}

/// The files a skin needs of the model beside the body (Peach's parasol and Toad, Link's hookshot), out of its
/// fighter's `names`: which one to copy, and as what. The game asks for the costume's number, or for the first
/// of its ten, and waits for good when there is none.
fn beside_body(names: &[String], fighter: &str, p: &Placement) -> Vec<(String, String)> {
    let have = numbered(names, &format!("{fighter}Etc"));
    let like = [p.base_no, p.base_no / 10 * 10].iter().find_map(|no| have.iter().find(|n| n.0 == *no));
    let Some((_, from)) = like.or_else(|| have.first()) else { return Vec::new() };
    let stem = &from[..from.len() - 6];
    let wanted = BTreeSet::from([p.file_no, p.file_no / 10 * 10]).into_iter().filter(|no| !have.iter().any(|n| n.0 == *no));
    wanted.map(|no| (from.clone(), format!("{stem}{no:02}.pac"))).collect()
}

const KIRBY: u32 = 0x06;

/// The files a Kirby skin needs for what Kirby copies: the file number of the fighter's hat, and its bytes. The
/// game asks for some fighters' hats by Kirby's own costume (`FitKirbyDonkey50.pac` with costume 50), and waits
/// for good when there is none. Those are the fighters with a hat past 00 among `names`, the files of Kirby's
/// folder: the others have one hat for every costume (`FitKirbyMarth00.pac`, `FitKirbyFox.pac`). The base
/// costume's hat may be the disc's (Project+'s card has 06 on for most); one the card has, when that can't be read.
fn kirby_hats(
    names: &[String],
    p: &Placement,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    disc: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for f in &FIGHTERS {
        let hats = numbered(names, &format!("Kirby{}", f.name));
        let by_costume = hats.iter().any(|h| h.0 != 0);
        let Some((_, first)) = hats.first().filter(|_| by_costume && hats.iter().all(|h| h.0 != p.file_no)) else {
            continue;
        };
        let own = hats.iter().find(|h| h.0 == p.base_no);
        let on_disc = || disc(&format!("fighter/kirby/FitKirby{}{:02}.pac", f.name, p.base_no));
        let data = match own {
            Some((_, name)) => read(name)?,
            None => match on_disc() {
                Some(data) => data,
                None => read(first)?,
            },
        };
        out.push((format!("FitKirby{}{:02}.pac", f.name, p.file_no), data));
    }
    Ok(out)
}

/// Names the effects in a copied `Etc` file after the costume it is for, `no`. Sonic, Knuckles and R.O.B. have
/// their effects there, a set for each costume (`ef_sonicX05`), and Project+ looks for the set by the costume's
/// number (its EffectsEX.asm): under another one's name none of them show. Other files stay as they are.
fn name_effects(etc: &mut [u8], no: u32) {
    const START: &[u8] = b"ef_";
    let digits = format!("{no:02}");
    let mut at = 0;
    while let Some(found) = etc[at..].windows(START.len()).position(|w| w == START) {
        let name = at + found + START.len();
        let end = name + etc[name..].iter().take_while(|c| c.is_ascii_alphanumeric()).count();
        if etc.get(end) == Some(&0) && end >= name + 4 && etc[end - 3] == b'X' && etc[end - 2..end].iter().all(u8::is_ascii_digit) {
            etc[end - 2..end].copy_from_slice(digits.as_bytes());
        }
        at = end;
    }
}

/// Places `requests` (in order: the earlier keeps its slot) on the card.
pub fn place(
    fighters: &BTreeMap<u32, CardFighter>,
    requests: &[SlotRequest],
) -> Vec<(String, Result<Placement, PlaceError>)> {
    let mut next: BTreeMap<u32, (usize, BTreeSet<u32>)> = BTreeMap::new();
    // The numbers given out, by folder: a skin's go to its partner's files too, so a Samus skin and a Zero
    // Suit Samus skin can't have the same one.
    let mut given: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
    let mut out = Vec::new();
    let mut placed = 0;
    for r in requests {
        let Some(card) = fighters.get(&r.kind).filter(|c| !c.list.is_empty()) else {
            out.push((r.sha256.clone(), Err(PlaceError::NoFighter)));
            continue;
        };
        let (count, used) = next
            .entry(r.kind)
            .or_insert_with(|| (card.list.len(), card.used.clone()));
        let base_slot = if (r.base_slot as usize) < card.list.len() {
            r.base_slot
        } else {
            0
        };
        let (colour, base_no) = card.list[base_slot as usize];
        let file_no = candidate_numbers(r.kind, u32::from(base_no))
            .into_iter()
            .find(|n| !used.contains(n) && !folders_of(r.kind).any(|f| given.get(f).is_some_and(|g| g.contains(n))));
        match file_no {
            Some(file_no) if *count < max_slots(r.kind) && placed < MAX_SKINS_ON => {
                placed += 1;
                for folder in folders_of(r.kind) {
                    given.entry(folder).or_default().insert(file_no);
                }
                if r.kind as u8 == GAME_WATCH {
                    used.extend(gw_numbers(gw_range(file_no)));
                } else {
                    used.insert(file_no);
                }
                out.push((
                    r.sha256.clone(),
                    Ok(Placement {
                        sha256: r.sha256.clone(),
                        kind: r.kind,
                        slot: *count as u32,
                        base_slot,
                        base_no: u32::from(base_no),
                        file_no,
                        colour,
                    }),
                ));
                *count += 1;
            }
            _ => out.push((r.sha256.clone(), Err(PlaceError::Full))),
        }
    }
    out
}

/// An RGBA8 picture (row-major).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    /// Scaled to `w` x `h` (bilinear).
    pub fn resized(&self, w: u32, h: u32) -> Image {
        if self.width == w && self.height == h {
            return self.clone();
        }
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let sx = self.width as f32 / w as f32;
        let sy = self.height as f32 / h as f32;
        let at = |x: u32, y: u32, c: usize| -> f32 {
            let x = x.min(self.width - 1);
            let y = y.min(self.height - 1);
            f32::from(self.rgba[((y * self.width + x) * 4) as usize + c])
        };
        for y in 0..h {
            let fy = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
            let (y0, ty) = (fy.floor() as u32, fy.fract());
            for x in 0..w {
                let fx = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
                let (x0, tx) = (fx.floor() as u32, fx.fract());
                for c in 0..4 {
                    let top = at(x0, y0, c) * (1.0 - tx) + at(x0 + 1, y0, c) * tx;
                    let bottom = at(x0, y0 + 1, c) * (1.0 - tx) + at(x0 + 1, y0 + 1, c) * tx;
                    rgba[((y * w + x) * 4) as usize + c] =
                        (top * (1.0 - ty) + bottom * ty).round() as u8;
                }
            }
        }
        Image {
            width: w,
            height: h,
            rgba,
        }
    }

    /// As a texture of `w` x `h`: 8-bit indexed, as P+'s own portraits and icons are.
    pub fn pixels(&self, w: u32, h: u32) -> TextureSource {
        let img = self.resized(w, h);
        let (indices, palette) = encode_indexed(w as usize, h as usize, &img.rgba);
        TextureSource::Indexed {
            width: w as u16,
            height: h as u16,
            indices,
            palette,
        }
    }
}

/// A placed skin with its files.
pub struct SkinData {
    pub placement: Placement,
    /// The costume file as the game loads it.
    pub pac: Vec<u8>,
    /// CSS portrait, stock icon, battle portrait, when the skin came with them.
    pub csp: Option<Image>,
    pub stc: Option<Image>,
    pub bp: Option<Image>,
}

/// A battle portrait's file with the picture `img`, as the stock file `base` is made: a file of its own (the
/// game reads it into a buffer its own files fit).
fn battle_portrait(base: &[u8], img: &Image) -> Result<Vec<u8>, String> {
    use ppo_brawl_assets::formats::brres::{parse_brres, parse_tex0};
    let tex = parse_brres(base)
        .ok()
        .and_then(|b| b.files.into_iter().find(|x| x.tag == "TEX0"))
        .ok_or("The battle portrait has no texture")?;
    let size = parse_tex0(&tex.data, &tex.name).map_err(|e| e.to_string())?;
    new_brres(&[NewTexture { name: tex.name, source: img.pixels(size.width, size.height) }])
}

/// The pictures of a skin in the place of a costume of the build's.
pub struct ReplacedLook {
    pub kind: u32,
    /// The CSS slots that load the costume's file (Game & Watch's share theirs).
    pub slots: Vec<u32>,
    pub csp: Option<Image>,
    pub stc: Option<Image>,
    pub bp: Option<Image>,
}

/// Gives the slots of `looks` the skins' own pictures, in `files` (what the card gets already, which may have the
/// same files for extra slots) or in the card's own files. A picture a skin lacks stays the costume's.
pub fn replace_pictures(vol: &Fat32Volume, root: &str, files: &mut Vec<CardFile>, looks: &[ReplacedLook]) -> Result<(), String> {
    // `img` as the textures `names` of the file at `path`: the first has the pixels, the others share them.
    let mut set = |path: String, names: Vec<String>, img: &Image, (w, h): (u32, u32)| -> Result<(), String> {
        let at = files.iter().position(|f| f.path == path);
        let old = match at {
            Some(i) => std::mem::take(&mut files[i].data),
            None => match vol.read_file(&path) {
                Ok(data) => data,
                Err(_) => return Ok(()),
            },
        };
        let Some((first, others)) = names.split_first() else { return Ok(()) };
        let mut data = add_textures(&old, &[NewTexture { name: first.clone(), source: img.pixels(w, h) }])?;
        if !others.is_empty() {
            let copies: Vec<NewTexture> = others.iter().map(|n| NewTexture { name: n.clone(), source: TextureSource::CopyOf(first.clone()) }).collect();
            data = add_textures(&data, &copies)?;
        }
        match at {
            Some(i) => files[i].data = data,
            None => files.push(CardFile { path, data }),
        }
        Ok(())
    };
    let mut faces = Vec::new();
    for look in looks {
        let f = by_kind(look.kind).ok_or("Unknown fighter")?;
        if let Some(img) = &look.csp {
            let names = look.slots.iter().map(|s| format!("MenSelchrFaceB.{:03}", u32::from(f.char_no) * 10 + 1 + s)).collect();
            set(format!("{root}/pf/menu/common/char_bust_tex/MenSelchrFaceB{:02}0.brres", f.char_no), names, img, (128, 160))?;
        }
        if let Some(img) = &look.stc {
            let names = look.slots.iter().map(|s| format!("InfStc.{:04}", f.picture(*s))).collect();
            set(format!("{root}/pf/menu/common/StockFaceTex.brres"), names, img, (32, 32))?;
        }
        if let Some(img) = &look.bp {
            for slot in &look.slots {
                let path = format!("{root}/pf/info/portrite/InfFace{:04}.brres", f.picture(*slot));
                if let Ok(base) = vol.read_file(&path) {
                    faces.push(CardFile { data: battle_portrait(&base, img)?, path });
                }
            }
        }
    }
    files.extend(faces);
    Ok(())
}

/// The files the card gets for `skins` (placed on this card). `disc`: the Brawl disc, for what the card leaves to it.
pub fn overlay_files(
    vol: &Fat32Volume,
    root: &str,
    fighters: &BTreeMap<u32, CardFighter>,
    skins: &[SkinData],
    disc: Option<&DiscRead>,
) -> Result<Vec<CardFile>, String> {
    let mut files: Vec<CardFile> = Vec::new();
    let mut kinds: BTreeMap<u32, Vec<&SkinData>> = BTreeMap::new();
    for s in skins {
        kinds.entry(s.placement.kind).or_default().push(s);
    }
    let read = |path: &str| {
        vol.read_file(path)
            .map_err(|e| format!("Could not read {path}: {e}"))
    };
    // (Each file once: an image is read through DolphinTool, a start of it each time.)
    let from_disc: RefCell<BTreeMap<String, Option<Vec<u8>>>> = RefCell::default();
    let disc = |path: &str| from_disc.borrow_mut().entry(path.to_owned()).or_insert_with(|| disc?(path)).clone();
    let mut stock_adds: Vec<NewTexture> = Vec::new();
    for (kind, skins) in &kinds {
        let f: &Fighter = by_kind(*kind).ok_or("Unknown fighter")?;
        let card = fighters.get(kind).ok_or("The fighter is not on the card")?;
        // Masquerade's list.
        let mut masq: Vec<u8> = card.list.iter().flat_map(|p| [p.0, p.1]).collect();
        let mut placed: Vec<&&SkinData> = skins.iter().collect();
        placed.sort_by_key(|s| s.placement.slot);
        for s in &placed {
            masq.extend([s.placement.colour, s.placement.file_no as u8]);
        }
        masq.extend([MASQ_END, 0]);
        masq.resize(masq.len().max(MASQ_BYTES), 0);
        masq.truncate(MASQ_BYTES);
        files.push(CardFile {
            path: masq_path(root, *kind).ok_or("Unknown fighter")?,
            data: masq,
        });

        let mut csp_adds: Vec<NewTexture> = Vec::new();
        let mut csp_names: BTreeSet<String> = BTreeSet::new();
        let csp_file = format!(
            "{root}/pf/menu/common/char_bust_tex/MenSelchrFaceB{:02}0.brres",
            f.char_no
        );
        let csp = read(&csp_file).ok();
        if let Some(csp) = &csp {
            if let Ok(b) = ppo_brawl_assets::formats::brres::parse_brres(csp) {
                csp_names.extend(
                    b.files
                        .into_iter()
                        .filter(|x| x.tag == "TEX0")
                        .map(|x| x.name),
                );
            }
        }
        for s in placed {
            let p = &s.placement;
            // The skin.
            files.push(CardFile {
                path: costume_file_path(root, *kind, p.file_no).ok_or("Unknown fighter")?,
                data: s.pac.clone(),
            });
            // The files that follow the number.
            for (folder, name) in f.partners {
                let dir = fighter_dir(root, folder);
                let have = numbered(&file_names(vol, &dir), name);
                let from = have
                    .iter()
                    .find(|n| n.0 == p.base_no)
                    .or_else(|| have.first());
                if let Some((_, from)) = from {
                    let stem = &from[..from.len() - 6];
                    files.push(CardFile {
                        path: format!("{dir}/{stem}{:02}.pac", p.file_no),
                        data: read(&format!("{dir}/{from}"))?,
                    });
                }
            }
            let own_dir = fighter_dir(root, f.folder);
            for (from, to) in beside_body(&file_names(vol, &own_dir), f.name, p) {
                let path = format!("{own_dir}/{to}");
                if !files.iter().any(|x| x.path == path) {
                    let mut data = read(&format!("{own_dir}/{from}"))?;
                    if let Some((no, _)) = numbered(std::slice::from_ref(&to), &format!("{}Etc", f.name)).first() {
                        name_effects(&mut data, *no);
                    }
                    files.push(CardFile { path, data });
                }
            }
            if *kind == KIRBY {
                let hats = kirby_hats(&file_names(vol, &own_dir), p, &|name| read(&format!("{own_dir}/{name}")), &disc)?;
                files.extend(hats.into_iter().map(|(name, data)| CardFile { path: format!("{own_dir}/{name}"), data }));
            }
            // CSS portrait.
            let base_tex = format!(
                "MenSelchrFaceB.{:03}",
                u32::from(f.char_no) * 10 + 1 + p.base_slot
            );
            let first_tex = format!("MenSelchrFaceB.{:03}", u32::from(f.char_no) * 10 + 1);
            let name = format!(
                "MenSelchrFaceB.{:03}",
                u32::from(f.char_no) * 10 + 1 + p.slot
            );
            let source = match &s.csp {
                Some(img) => Some(img.pixels(128, 160)),
                None if csp_names.contains(&base_tex) => Some(TextureSource::CopyOf(base_tex)),
                None if csp_names.contains(&first_tex) => Some(TextureSource::CopyOf(first_tex)),
                None => None,
            };
            if let Some(source) = source {
                csp_adds.push(NewTexture { name, source });
            }
            // Battle portrait.
            let face = |slot: u32| {
                format!(
                    "{root}/pf/info/portrite/InfFace{:04}.brres",
                    f.picture(slot)
                )
            };
            if let Ok(base) = read(&face(p.base_slot)) {
                let data = match &s.bp {
                    Some(img) => battle_portrait(&base, img)?,
                    None => base,
                };
                files.push(CardFile {
                    path: face(p.slot),
                    data,
                });
            }
            // Stock icon.
            let stock = |slot: u32| format!("InfStc.{:04}", f.picture(slot));
            stock_adds.push(NewTexture {
                name: stock(p.slot),
                source: match &s.stc {
                    Some(img) => img.pixels(32, 32),
                    None => TextureSource::CopyOf(stock(p.base_slot)),
                },
            });
        }
        if let (Some(csp), false) = (csp, csp_adds.is_empty()) {
            files.push(CardFile {
                path: csp_file,
                data: add_textures(&csp, &csp_adds)?,
            });
        }
    }
    if !stock_adds.is_empty() {
        let path = format!("{root}/pf/menu/common/StockFaceTex.brres");
        if let Ok(stock) = read(&path) {
            // (A base slot without an icon of its own: the fighter's first.)
            let names: BTreeSet<String> = ppo_brawl_assets::formats::brres::parse_brres(&stock)
                .map(|b| {
                    b.files
                        .into_iter()
                        .filter(|x| x.tag == "TEX0")
                        .map(|x| x.name)
                        .collect()
                })
                .unwrap_or_default();
            let adds: Vec<NewTexture> = stock_adds
                .into_iter()
                .filter_map(|a| match a.source {
                    TextureSource::CopyOf(from) if !names.contains(&from) => {
                        let n: u32 = from["InfStc.".len()..].parse().ok()?;
                        let first = format!("InfStc.{:04}", (n - 1) / 50 * 50 + 1);
                        names.contains(&first).then_some(NewTexture {
                            name: a.name,
                            source: TextureSource::CopyOf(first),
                        })
                    }
                    source => Some(NewTexture {
                        name: a.name,
                        source,
                    }),
                })
                .collect();
            files.push(CardFile {
                path,
                data: add_textures(&stock, &adds)?,
            });
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fighter(kind: u32, list: &[(u8, u8)], used: &[u32]) -> CardFighter {
        let mut u: BTreeSet<u32> = list.iter().map(|p| u32::from(p.1)).collect();
        u.extend(used);
        CardFighter {
            kind,
            list: list.to_vec(),
            used: u,
        }
    }

    fn req(sha: &str, kind: u32, base_slot: u32) -> SlotRequest {
        SlotRequest {
            sha256: sha.into(),
            kind,
            base_slot,
        }
    }

    #[test]
    fn skins_go_after_the_list_in_free_numbers() {
        let mut fighters = BTreeMap::new();
        fighters.insert(0, fighter(0, &[(0, 0), (9, 6), (1, 3)], &[50, 51]));
        fighters.insert(0x17, fighter(0x17, &[(0, 4), (1, 7)], &[]));
        let out = place(
            &fighters,
            &[
                req("a", 0, 1),
                req("b", 0, 9),
                req("c", 0x17, 1),
                req("d", 0x2b, 0),
                req("e", 0x17, 0),
            ],
        );
        let ok = |i: usize| out[i].1.clone().unwrap();
        assert_eq!(
            (ok(0).slot, ok(0).file_no, ok(0).colour, ok(0).base_no),
            (3, 52, 9, 6)
        );
        // A base slot past the list stands for the first.
        assert_eq!((ok(1).slot, ok(1).file_no, ok(1).base_slot), (4, 53, 0));
        // Wario: a classic-jacket base keeps 6-11; a biker one 48 on.
        assert_eq!((ok(2).slot, ok(2).file_no), (2, 6));
        assert_eq!(out[3].1, Err(PlaceError::NoFighter));
        assert_eq!((ok(4).slot, ok(4).file_no), (3, 48));
    }

    #[test]
    fn fifty_slots_at_most() {
        let list: Vec<(u8, u8)> = (0..48).map(|i| (0, i)).collect();
        let mut fighters = BTreeMap::new();
        fighters.insert(0, fighter(0, &list, &[]));
        let out = place(&fighters, &[req("a", 0, 0), req("b", 0, 0), req("c", 0, 0)]);
        assert_eq!(out[0].1.as_ref().unwrap().slot, 48);
        assert_eq!(out[1].1.as_ref().unwrap().slot, 49);
        assert_eq!(out[2].1, Err(PlaceError::Full));
    }

    #[test]
    fn knuckles_list_ends_before_the_data_after_it() {
        let list: Vec<(u8, u8)> = (0..18).map(|i| (0, i)).collect();
        let fighters = BTreeMap::from([(0x35, fighter(0x35, &list, &[]))]);
        let requests: Vec<SlotRequest> = (0..9).map(|i| req(&i.to_string(), 0x35, 0)).collect();
        let out = place(&fighters, &requests);
        assert_eq!(out[6].1.as_ref().unwrap().slot, 24);
        assert!(out[7..].iter().all(|o| o.1 == Err(PlaceError::Full)));
    }

    #[test]
    fn no_more_slots_than_the_games_map_has() {
        let fighters: BTreeMap<u32, CardFighter> = (0..3).map(|k| (k, fighter(k, &[(0, 0)], &[]))).collect();
        let requests: Vec<SlotRequest> = (0..70).map(|i| req(&i.to_string(), i % 3, 0)).collect();
        let out = place(&fighters, &requests);
        assert!(out[..MAX_SKINS_ON].iter().all(|o| o.1.is_ok()));
        assert!(out[MAX_SKINS_ON..].iter().all(|o| o.1 == Err(PlaceError::Full)));
    }

    #[test]
    fn game_and_watch_takes_a_free_model_range() {
        let mut fighters = BTreeMap::new();
        let used: BTreeSet<u32> = (0..=29).collect();
        fighters.insert(
            0x14,
            CardFighter {
                kind: 0x14,
                list: vec![(0, 0), (1, 20)],
                used,
            },
        );
        let out = place(
            &fighters,
            &[req("a", 0x14, 0), req("b", 0x14, 0), req("c", 0x14, 0)],
        );
        assert_eq!(out[0].1.as_ref().unwrap().file_no, 30);
        assert_eq!(out[1].1.as_ref().unwrap().file_no, 40);
        assert_eq!(out[2].1, Err(PlaceError::Full));
    }

    #[test]
    fn fighters_that_share_files_never_share_a_number() {
        // Samus and Zero Suit Samus: each one's skin has files in the other's folder.
        let fighters: BTreeMap<u32, CardFighter> = [0x03, 0x04].map(|k| (k, fighter(k, &[(0, 0)], &[]))).into();
        let out = place(&fighters, &[req("a", 0x03, 0), req("b", 0x04, 0), req("c", 0x03, 0)]);
        let numbers: BTreeSet<u32> = out.iter().map(|(_, p)| p.as_ref().unwrap().file_no).collect();
        assert_eq!(numbers.len(), 3, "{out:?}");
    }

    #[test]
    fn a_skin_has_the_model_beside_the_body_under_its_number() {
        let names = ["FitPeach00.pac", "FitPeachEtc00.pac", "FitPeachEtc03.pac"].map(String::from);
        let placed = |base_no, file_no| Placement { base_no, file_no, ..place(&[(0, fighter(0, &[(0, 0)], &[]))].into(), &[req("a", 0, 0)])[0].1.clone().unwrap() };
        let copies = |base_no, file_no| {
            beside_body(&names, "Peach", &placed(base_no, file_no)).into_iter().map(|(from, to)| format!("{from} > {to}")).collect::<Vec<_>>()
        };
        assert_eq!(copies(3, 52), ["FitPeachEtc03.pac > FitPeachEtc50.pac", "FitPeachEtc03.pac > FitPeachEtc52.pac"]);
        // (One without its own has the first of its ten.)
        assert_eq!(copies(5, 7), ["FitPeachEtc00.pac > FitPeachEtc07.pac"]);
        assert!(beside_body(&names, "Mario", &placed(0, 50)).is_empty());
    }

    #[test]
    fn a_kirby_skin_has_the_hats_that_go_by_kirbys_costume() {
        let names = [
            "FitKirby06.pac", "FitKirbyDonkey.pac", "FitKirbyDonkey06.pac", "FitKirbyDonkey20.pac", "FitKirbyDonkey_R.pac",
            "FitKirbyFox.pac", "FitKirbyMarth00.pac", "FitKirbyMarthSpy.pac", "FitKirbyPurin00.pac", "FitKirbyPurin06.pac",
        ]
        .map(String::from);
        let placed = |base_no| Placement { base_no, ..place(&[(6, fighter(6, &[(0, 0)], &[]))].into(), &[req("a", 6, 0)])[0].1.clone().unwrap() };
        let read = |name: &str| Ok(format!("card {name}").into_bytes());
        let hats = |base_no, disc: &dyn Fn(&str) -> Option<Vec<u8>>| {
            kirby_hats(&names, &placed(base_no), &read, disc).unwrap().into_iter().map(|(to, data)| format!("{to}: {}", String::from_utf8(data).unwrap())).collect::<Vec<_>>()
        };
        let disc = |path: &str| Some(format!("disc {path}").into_bytes());
        // Not Fox's or Marth's, the same for every costume.
        assert_eq!(hats(6, &disc), ["FitKirbyDonkey50.pac: card FitKirbyDonkey06.pac", "FitKirbyPurin50.pac: card FitKirbyPurin06.pac"]);
        // The disc has the first costumes' of most.
        assert_eq!(hats(0, &disc), ["FitKirbyDonkey50.pac: disc fighter/kirby/FitKirbyDonkey00.pac", "FitKirbyPurin50.pac: card FitKirbyPurin00.pac"]);
        // Without it, another costume's.
        assert_eq!(hats(0, &|_| None), ["FitKirbyDonkey50.pac: card FitKirbyDonkey06.pac", "FitKirbyPurin50.pac: card FitKirbyPurin00.pac"]);
    }

    #[test]
    fn a_copys_effects_go_by_its_own_number() {
        let named = |etc: &[u8], no| {
            let mut etc = etc.to_vec();
            name_effects(&mut etc, no);
            etc
        };
        assert_eq!(named(b"\0\0ef_sonicX00\0\0TexX00\0", 50), b"\0\0ef_sonicX50\0\0TexX00\0");
        assert_eq!(named(b"ef_knucklesX34\0ef_robotX05\0", 7), b"ef_knucklesX07\0ef_robotX07\0");
        // Not a costume's set, or cut short.
        for other in [&b"ef_sonic\0"[..], b"ef_X00\0", b"ef_sonicX0a\0", b"ef_sonicX00", b"ef_", b""] {
            assert_eq!(named(other, 50), other);
        }
    }

    #[test]
    fn numbered_files_only() {
        let names: Vec<String> = [
            "FitKirbyDonkey06.pac",
            "FitKirbyDonkey_R.pac",
            "FitKirbyDonkey.pac",
            "FitKirbyDiddy00.pac",
            "fitkirbydonkey20.PAC",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            numbered(&names, "KirbyDonkey"),
            vec![
                (6, "FitKirbyDonkey06.pac".into()),
                (20, "fitkirbydonkey20.PAC".into())
            ]
        );
    }
}
