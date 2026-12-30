//! The pictures of a skin that takes the place of a costume in another build (docs/design/skins-library.md §7.2): the
//! character select's portrait, the match's portrait and the stock icon of every CSS slot that loads the costume's file.
//!
//! Which slots do: a BrawlEx build's `BrawlEx/CSSSlotConfig` says it for the fighters that have one there, and Brawl's
//! program has a list of its own ([`BRAWL`]) for the others and for vanilla.
//! The pictures are painted into the files the build has (the card's, else the disc's), each in the format and size
//! it has there, so that every file is as long as the game expects:
//!
//! - `info/portrite/InfFace<n>.brres`, the match's portrait,
//! - `menu/common/StockFaceTex.brres`, the match's stock icons,
//! - `menu/common/char_bust_tex/MenSelchrFaceB<CharNo>0.brres`, the portraits of a mod's character select, and in every
//!   build of the plugin's cards on the stage select,
//! - `menu2/sc_selcharacter.pac` and `sc_selmap.pac`, which have portraits and stock icons of their own: vanilla's
//!   character select and the players' icons on its stage select are those.
//!
//! A picture that can't be painted stays the costume's; the skin plays all the same.

use crate::brres_edit::{add_textures, NewTexture};
use crate::card_overlay::CardFile;
use crate::costume_slots::costume_file_no;
use crate::extra_slots::Image;
use crate::fighters::by_kind;
use crate::pack::DiscRead;
use crate::stock_pictures::texture;
use crate::texture_skins::repaint;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::arc::{is_arc, with_changed_entries};
use ppo_brawl_assets::formats::brres::{is_brres, parse_brres};
use ppo_brawl_assets::formats::lz77::{compress_lz77, decompress, detect_compression};
use ppo_core::Scope;
use std::collections::BTreeMap;

const LOG: Scope = Scope::new("skins/cards");

/// The file number of each CSS slot of vanilla Brawl's fighters, by gmCharacterKind (Rev 1's `main.dol`, the lists of
/// the table at 0x80455458).
#[rustfmt::skip]
const BRAWL: [(u32, &[u8]); 36] = [
    (0x00, &[0, 6, 3, 4, 5, 2]), (0x01, &[0, 4, 1, 3, 2, 5]), (0x02, &[0, 1, 3, 5, 6, 4]), (0x03, &[0, 3, 1, 5, 4, 2]),
    (0x04, &[0, 3, 1, 5, 4, 2]), (0x05, &[0, 1, 3, 4, 5, 6]), (0x06, &[0, 4, 3, 1, 2, 5]), (0x07, &[0, 4, 1, 2, 3, 5]),
    (0x08, &[0, 1, 2, 3]), (0x09, &[0, 5, 1, 3, 4, 6]), (0x0a, &[0, 4, 1, 2, 3, 5]), (0x0b, &[0, 5, 4, 2, 3, 6]),
    (0x0c, &[0, 4, 1, 3, 5, 6]), (0x0d, &[0, 5, 1, 3, 2, 4]), (0x0e, &[0, 1, 3, 5, 2, 4]), (0x0f, &[0, 1, 3, 5, 2, 4]),
    (0x10, &[0, 1, 3, 4, 2, 5]), (0x13, &[0, 1, 2, 4, 5, 3]), (0x14, &[0, 1, 4, 3, 2, 5]), (0x15, &[0, 5, 3, 1, 2, 4]),
    (0x16, &[0, 4, 3, 2, 1, 5]), (0x17, &[0, 1, 5, 2, 4, 3, 6, 7, 9, 8, 10, 11]), (0x18, &[0, 4, 1, 2, 3, 5]),
    (0x19, &[0, 4, 1, 2, 3, 5]), (0x1a, &[0, 4, 1, 5, 2, 3]), (0x1b, &[0, 4, 1, 3, 2, 5]), (0x1c, &[0, 5, 4, 6, 2, 3]),
    (0x23, &[0, 6, 2, 5, 3, 4]), (0x24, &[0, 1, 4, 5, 2]), (0x25, &[0, 5, 1, 3, 2, 4]), (0x26, &[0, 6, 5, 4, 3, 2]),
    (0x27, &[0, 1, 4, 3, 2]), (0x28, &[0, 1, 3, 4, 5, 6]), (0x29, &[0, 1, 4, 2, 3, 5]), (0x2a, &[0, 1, 3, 4, 2, 5]),
    (0x2b, &[0, 5, 4, 2, 1]),
];

/// The most costumes a BrawlEx slot lists.
const MOST_SLOTS: usize = 50;

/// From here a BrawlEx slot is a fighter of the mod's own, whatever kind its file names (as in mod_characters.rs).
const FIRST_EX_SLOT: u8 = 0x3f;

/// A skin in the place of the costume file `no` of a fighter.
pub struct BuildLook {
    pub kind: u32,
    pub no: u32,
    /// CSS portrait, stock icon, battle portrait, when the skin has them.
    pub pictures: [Option<Image>; 3],
}

/// The archives with pictures of their own: the card's path under `pf/`, and the disc's.
const PACKS: [(&str, &str); 2] = [
    ("menu2/sc_selcharacter.pac", "menu2/sc_selcharacter_en.pac"),
    ("menu2/sc_selmap.pac", "menu2/sc_selmap_en.pac"),
];

/// How a build names its pictures: `InfFace<n>` and `InfStc.<n>` go by CharNo, `each` to a fighter, with `digits`.
#[derive(Clone, Copy)]
struct Numbers {
    each: u32,
    digits: usize,
}

/// The file number of each CSS slot, by fighter, as BrawlEx has them; None for a build without it.
fn brawlex_slots(vol: &Fat32Volume, root: &str) -> Option<BTreeMap<u32, Vec<u8>>> {
    let folder = format!("{root}/pf/BrawlEx/CSSSlotConfig");
    let dir = vol.lookup(&folder).ok().flatten().filter(|d| d.is_directory)?;
    let mut names: Vec<String> = vol.list_dir(dir.first_cluster).unwrap_or_default().into_iter().map(|e| e.name).collect();
    names.sort_by_key(|n| n.to_lowercase());
    let mut out = BTreeMap::new();
    let id = |n: &str| u8::from_str_radix(n.to_lowercase().strip_prefix("cssslot")?.strip_suffix(".dat")?, 16).ok();
    for name in names.iter().filter(|n| id(n).is_some_and(|id| id < FIRST_EX_SLOT)) {
        let Some(b) = vol.read_file(&format!("{folder}/{name}")).ok().filter(|b| b.starts_with(b"CSSC") && b.len() > 0x20) else { continue };
        // (Colour, file number) pairs; 0x0C ends them.
        let files = b[0x20..].as_chunks::<2>().0.iter().take_while(|p| p[0] != 0x0C && p[0] != 0xFF).map(|p| p[1]).take(MOST_SLOTS).collect();
        out.entry(u32::from(b[0x10])).or_insert(files);
    }
    Some(out)
}

/// How a build names its pictures, and the costume files of its fighters' CSS slots.
struct Lists {
    numbers: Numbers,
    ex: BTreeMap<u32, Vec<u8>>,
}

impl Lists {
    /// None: a build whose lists aren't known.
    fn read(vol: &Fat32Volume, root: &str, vanilla: bool) -> Option<Lists> {
        match brawlex_slots(vol, root) {
            Some(ex) => Some(Lists { numbers: Numbers { each: 50, digits: 4 }, ex }),
            None if vanilla => Some(Lists { numbers: Numbers { each: 10, digits: 3 }, ex: BTreeMap::new() }),
            None => None,
        }
    }

    /// The number in the name of the file each CSS slot of the fighter `kind` loads.
    fn files(&self, kind: u32) -> Option<Vec<u32>> {
        let of_brawl = || BRAWL.iter().find(|b| b.0 == kind).map(|b| b.1);
        let list = self.ex.get(&kind).map(Vec::as_slice).or_else(of_brawl)?;
        Some(list.iter().map(|&n| costume_file_no(kind, u32::from(n))).collect())
    }
}

/// The card's path under `pf/`, and the disc's, of a fighter's portraits.
fn portraits_path(char_no: u32) -> String {
    format!("menu/common/char_bust_tex/MenSelchrFaceB{char_no:02}0.brres")
}

/// A costume of a fighter on a build's character select.
pub struct BuildCostume {
    /// The number in its file's name: seldom its place on the character select.
    pub file: u32,
    /// Its portrait there, as PNG.
    pub portrait: Option<Vec<u8>>,
}

/// The costumes of the fighter `kind` on the character select of the build whose folder on the card is `root`, in its
/// order. Empty: not known.
pub fn costumes_shown(vol: &Fat32Volume, root: &str, vanilla: bool, disc: Option<&DiscRead>, kind: u32) -> Vec<BuildCostume> {
    let (Some(f), Some(files)) = (by_kind(kind), Lists::read(vol, root, vanilla).and_then(|l| l.files(kind))) else { return Vec::new() };
    let char_no = u32::from(f.char_no);
    let path = portraits_path(char_no);
    let read = vol.read_file(&format!("{root}/pf/{path}")).ok().or_else(|| disc?(&path));
    let portraits = read.and_then(|b| parse_brres(&b).ok());
    let portrait = |slot: u32| texture(portraits.as_ref()?, Some(&format!("MenSelchrFaceB.{:03}", char_no * 10 + slot + 1)), None);
    (0u32..).zip(files).map(|(slot, file)| BuildCostume { file, portrait: portrait(slot) }).collect()
}

/// The build's files with pictures painted into them.
struct Painted<'a> {
    vol: &'a Fat32Volume,
    disc: Option<&'a DiscRead>,
    root: String,
    /// By path under `pf/`: the file (None: the build has none), and whether it changed.
    files: BTreeMap<String, Option<(Vec<u8>, bool)>>,
}

impl Painted<'_> {
    /// Changes the file `path`, which the disc has as `on_disc`.
    fn change(&mut self, path: &str, on_disc: &str, change: impl FnOnce(&mut Vec<u8>) -> bool) -> bool {
        let read = || {
            let card = self.vol.read_file(&format!("{}/pf/{path}", self.root)).ok();
            card.or_else(|| self.disc.and_then(|disc| disc(on_disc))).map(|b| (b, false))
        };
        match self.files.entry(path.to_owned()).or_insert_with(read) {
            Some((file, changed)) => {
                let now = change(file);
                *changed |= now;
                now
            }
            None => false,
        }
    }
}

/// `img` as the texture `name` of `file`. Where others share the texture's bytes (a mod's portraits of one pose), it is
/// added beside them, and the file grows as Project+'s do for the extra slots.
fn paint(file: &mut Vec<u8>, name: &str, img: &Image, (w, h): (u32, u32)) -> bool {
    if repaint(file, Some(name), img) {
        return true;
    }
    let has = parse_brres(file).is_ok_and(|b| b.files.iter().any(|f| f.tag == "TEX0" && f.name == name));
    let added = has.then(|| add_textures(file, &[NewTexture { name: name.to_owned(), source: img.pixels(w, h) }]).ok()).flatten();
    added.map(|data| *file = data).is_some()
}

/// `data` (a BRRES, or an archive of them, packed or not) with the textures of `wanted` painted. None: it has none.
pub(crate) fn paint_all(data: &[u8], wanted: &BTreeMap<String, &Image>) -> Option<Vec<u8>> {
    if is_brres(data) {
        let mut file = data.to_vec();
        let done = wanted.iter().filter(|(name, img)| repaint(&mut file, Some(name), img)).count();
        return (done > 0).then_some(file);
    }
    if is_arc(data) {
        return with_changed_entries(data, |entry| paint_all(entry, wanted)).ok().flatten();
    }
    detect_compression(data)?;
    let file = paint_all(&decompress(data).ok()?, wanted)?;
    Some(compress_lz77(&file, data[0] == 0x11))
}

/// The files that give the costumes of `looks` the skins' pictures, in the build whose folder on the card is `root`
/// ("/vBrawl"); `vanilla`: its costumes are Brawl's own.
pub fn picture_files(vol: &Fat32Volume, root: &str, vanilla: bool, disc: Option<&DiscRead>, looks: &[BuildLook]) -> Vec<CardFile> {
    let Some(lists) = Lists::read(vol, root, vanilla) else { return Vec::new() };
    let numbers = lists.numbers;
    let mut painted = Painted { vol, disc, root: root.to_owned(), files: BTreeMap::new() };
    let mut in_pack: BTreeMap<String, &Image> = BTreeMap::new();
    for look in looks {
        let (Some(f), Some(files)) = (by_kind(look.kind), lists.files(look.kind)) else { continue };
        let char_no = u32::from(f.char_no);
        let [csp, stc, bp] = &look.pictures;
        for slot in (0u32..).zip(&files).filter(|(_, n)| **n == look.no).map(|(slot, _)| slot) {
            let (n, digits) = (char_no * numbers.each + slot + 1, numbers.digits);
            if let Some(img) = csp {
                let name = format!("MenSelchrFaceB.{:03}", char_no * 10 + slot + 1);
                let path = portraits_path(char_no);
                painted.change(&path, &path, |file| paint(file, &name, img, (128, 160)));
                in_pack.insert(name, img);
            }
            if let Some(img) = stc {
                let name = format!("InfStc.{n:0digits$}");
                painted.change("menu/common/StockFaceTex.brres", "menu/common/StockFaceTex_en.brres", |file| paint(file, &name, img, (32, 32)));
                in_pack.insert(name, img);
            }
            if let Some(img) = bp {
                let path = format!("info/portrite/InfFace{n:0digits$}.brres");
                if !painted.change(&path, &path, |file| repaint(file, None, img)) {
                    LOG.warn(format!("{root}: {path} stays the costume's"));
                }
            }
        }
    }
    for (path, on_disc) in PACKS.iter().filter(|_| !in_pack.is_empty()) {
        painted.change(path, on_disc, |file| paint_all(file, &in_pack).map(|new| *file = new).is_some());
    }
    let changed = painted.files.into_iter().filter_map(|(path, file)| Some((path, file.filter(|f| f.1)?.0)));
    changed.map(|(path, data)| CardFile { path: format!("{root}/pf/{path}"), data }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brres_edit::{new_brres, TextureSource};
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::formats::arc::{build_arc, parse_arc, ArcBuildFile};
    use ppo_brawl_assets::formats::brres::{decode_tex0, list_brres_textures};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn plain(w: u32, h: u32, colour: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: colour.repeat((w * h) as usize) }
    }

    /// A BRRES of red pictures.
    fn reds(names: &[&str], (w, h): (u32, u32)) -> Vec<u8> {
        let one = |n: &&str| NewTexture { name: (*n).to_owned(), source: plain(w, h, RED).pixels(w, h) };
        new_brres(&names.iter().map(one).collect::<Vec<_>>()).unwrap()
    }

    /// The first pixel of the texture `name`.
    fn pixel(brres: &[u8], name: &str) -> [u8; 4] {
        let textures = list_brres_textures(&parse_brres(brres).unwrap()).unwrap();
        let t = textures.iter().find(|t| t.tex.name == name).unwrap();
        decode_tex0(&t.tex, t.palette.as_ref()).unwrap().rgba[..4].try_into().unwrap()
    }

    fn look(kind: u32, no: u32) -> BuildLook {
        BuildLook { kind, no, pictures: [Some(plain(128, 160, BLUE)), Some(plain(32, 32, BLUE)), Some(plain(48, 56, BLUE))] }
    }

    fn card(dir: &std::path::Path, files: &[(&str, Vec<u8>)]) -> Fat32Volume {
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        for (path, data) in files {
            vol.write_file(path, data).unwrap();
        }
        vol
    }

    #[test]
    fn vanilla_shows_a_skins_pictures_in_the_slot_that_loads_its_costume() {
        let dir = temp_dir("build-pictures-vanilla");
        // Mario's file 06 is his second slot. The pack is the card's, the rest the disc's.
        let (csps, icons) = (reds(&["MenSelchrFaceB.001", "MenSelchrFaceB.002"], (128, 160)), reds(&["InfStc.001", "InfStc.002"], (32, 32)));
        let file = |file_index, data| ArcBuildFile { r#type: 1, file_index, data };
        let packed = compress_lz77(&csps, false);
        let faces = build_arc("char_bust_tex_lz77", &[file(0, &packed), file(1, b"not a picture")]);
        let pack = compress_lz77(&build_arc("sc_selcharacter_en", &[file(20, &faces), file(90, &icons)]), false);
        let stages = build_arc("sc_selmap_en", &[file(40, &icons)]);
        let vol = card(&dir, &[("/vBrawl/pf/menu2/sc_selcharacter.pac", pack), ("/vBrawl/pf/menu2/sc_selmap.pac", stages)]);
        let face = reds(&["InfFace.002"], (48, 56));
        let on_disc: BTreeMap<&str, Vec<u8>> = [
            ("info/portrite/InfFace002.brres", face.clone()),
            ("menu/common/StockFaceTex_en.brres", icons.clone()),
            ("menu/common/char_bust_tex/MenSelchrFaceB000.brres", csps.clone()),
        ]
        .into();
        let disc: DiscRead = std::sync::Arc::new(move |p: &str| on_disc.get(p).cloned());

        let files: BTreeMap<String, Vec<u8>> =
            picture_files(&vol, "/vBrawl", true, Some(&disc), &[look(0, 6)]).into_iter().map(|f| (f.path, f.data)).collect();
        let of = |path: &str| files.get(&format!("/vBrawl/pf/{path}")).unwrap();
        assert_eq!(files.len(), 5);
        assert_eq!(pixel(of("info/portrite/InfFace002.brres"), "InfFace.002"), BLUE);
        assert_eq!(of("info/portrite/InfFace002.brres").len(), face.len());
        let same_but_two = |file: &[u8], name: &str, old: &[u8]| {
            assert_eq!((pixel(file, &format!("{name}.001")), pixel(file, &format!("{name}.002")), file.len()), (RED, BLUE, old.len()));
        };
        same_but_two(of("menu/common/StockFaceTex.brres"), "InfStc", &icons);
        same_but_two(of("menu/common/char_bust_tex/MenSelchrFaceB000.brres"), "MenSelchrFaceB", &csps);
        same_but_two(&parse_arc(of("menu2/sc_selmap.pac")).unwrap().entries[0].data, "InfStc", &icons);
        // The pack is packed as it was, at both depths.
        let new = of("menu2/sc_selcharacter.pac");
        assert_eq!(new[0], 0x10);
        let entries = parse_arc(&decompress(new).unwrap()).unwrap().entries;
        same_but_two(&entries[1].data, "InfStc", &icons);
        let inner = parse_arc(&entries[0].data).unwrap().entries;
        assert_eq!((inner[0].data[0], inner[1].data.as_slice()), (0x10, b"not a picture".as_slice()));
        same_but_two(&decompress(&inner[0].data).unwrap(), "MenSelchrFaceB", &csps);

        // The player picks by what the character select shows: his second costume, whatever its file's number.
        let shown = costumes_shown(&vol, "/vBrawl", true, Some(&disc), 0);
        assert_eq!(shown.iter().map(|c| c.file).collect::<Vec<_>>(), [0, 6, 3, 4, 5, 2]);
        assert_eq!(shown.iter().map(|c| c.portrait.is_some()).collect::<Vec<_>>(), [true, true, false, false, false, false]);
        let ganon = costumes_shown(&vol, "/vBrawl", true, None, 0x16);
        assert_eq!((ganon[1].file, ganon[4].file, ganon[4].portrait.is_none()), (4, 1, true));
        assert!(costumes_shown(&vol, "/vBrawl", false, Some(&disc), 0).is_empty());

        // A costume no slot loads, a skin without pictures, and another build without BrawlEx's lists: nothing.
        assert!(picture_files(&vol, "/vBrawl", true, Some(&disc), &[look(0, 1)]).is_empty());
        let bare = BuildLook { pictures: [None, None, None], ..look(0, 6) };
        assert!(picture_files(&vol, "/vBrawl", true, Some(&disc), &[bare]).is_empty());
        assert!(picture_files(&vol, "/vBrawl", false, Some(&disc), &[look(0, 6)]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_brawlex_build_says_which_slots_load_a_costume() {
        let dir = temp_dir("build-pictures-ex");
        // Fox (CharNo 6): files 0, 21 and 21 again.
        let mut slots = b"CSSC".to_vec();
        slots.resize(0x20, 0);
        slots[0x10] = 7;
        slots.extend([7, 0, 0, 21, 1, 21, 0x0C, 0, 9, 21]);
        // A fighter of the mod's own, whose file names his kind, and Marth, who has no file: Brawl's list, 0, 1, 2, 4.
        let mut another = slots.clone();
        another[0x21] = 21;
        // His portraits share one pose, as many of a mod's do.
        let shared = |name: &str| NewTexture { name: name.into(), source: TextureSource::CopyOf("MenSelchrFaceB.061".into()) };
        let csps = add_textures(&reds(&["MenSelchrFaceB.061"], (128, 160)), &[shared("MenSelchrFaceB.062"), shared("MenSelchrFaceB.063")]).unwrap();
        let face = |name: &str| reds(&[name], (48, 56));
        let vol = card(
            &dir,
            &[
                ("/Cobalt/pf/BrawlEx/CSSSlotConfig/CSSSlot3F.dat", another),
                ("/Cobalt/pf/BrawlEx/CSSSlotConfig/CSSSlot07.dat", slots),
                ("/Cobalt/pf/info/portrite/InfFace0804.brres", face("InfFace.0804")),
                ("/Cobalt/pf/info/portrite/InfFace0301.brres", face("InfFace.0301")),
                ("/Cobalt/pf/info/portrite/InfFace0302.brres", face("Fox_Two_BP")),
                ("/Cobalt/pf/info/portrite/InfFace0303.brres", face("InfFace.0303")),
                ("/Cobalt/pf/menu/common/char_bust_tex/MenSelchrFaceB060.brres", csps),
            ],
        );
        let files: BTreeMap<String, Vec<u8>> =
            picture_files(&vol, "/Cobalt", false, None, &[look(7, 21)]).into_iter().map(|f| (f.path, f.data)).collect();
        let of = |path: &str| files.get(&format!("/Cobalt/pf/{path}")).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(pixel(of("info/portrite/InfFace0302.brres"), "Fox_Two_BP"), BLUE);
        assert_eq!(pixel(of("info/portrite/InfFace0303.brres"), "InfFace.0303"), BLUE);
        let csps = of("menu/common/char_bust_tex/MenSelchrFaceB060.brres");
        let marth = picture_files(&vol, "/Cobalt", false, None, &[look(0x13, 4)]);
        assert_eq!(marth.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/Cobalt/pf/info/portrite/InfFace0804.brres"]);
        assert_eq!(["061", "062", "063"].map(|n| pixel(csps, &format!("MenSelchrFaceB.{n}"))), [RED, BLUE, BLUE]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
