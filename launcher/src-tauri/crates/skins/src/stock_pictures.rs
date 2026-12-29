//! Project+'s own pictures of a costume: its portrait on the character select screen, its stock icon and
//! its battle portrait, as PNG. They show for a skin that came without them, as in the game
//! (extra_slots.rs gives its slot copies of these).

use crate::extra_slots::{Image, PPLUS_ROOT};
use crate::fighters::by_kind;
use crate::import::encode_png;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::formats::brres::{decode_tex0, parse_brres, parse_plt0, parse_tex0, Brres};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// CSS portrait, stock icon, battle portrait.
pub type Pictures = [Option<Arc<Vec<u8>>>; 3];

/// The pictures read so far, of the card as it was (its size and time).
#[derive(Default)]
pub struct StockPictures {
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    card: PathBuf,
    stamp: Option<(u64, std::time::SystemTime)>,
    pictures: HashMap<(u32, u32), Pictures>,
}

/// The texture `name` of a file, or `first` when it has none of that name (a slot past the fighter's own).
pub(crate) fn texture(file: &Brres, name: Option<&str>, first: Option<&str>) -> Option<Vec<u8>> {
    let find = |name: Option<&str>| file.files.iter().find(|f| f.tag == "TEX0" && name.is_none_or(|n| f.name == n));
    let tex = find(name).or_else(|| first.and_then(|f| find(Some(f))))?;
    let info = parse_tex0(&tex.data, &tex.name).ok()?;
    let palette = file.files.iter().find(|f| f.tag == "PLT0" && f.name == tex.name).and_then(|p| parse_plt0(&p.data, &p.name).ok());
    let img = decode_tex0(&info, palette.as_ref()).ok()?;
    encode_png(&Image { width: img.width, height: img.height, rgba: img.rgba }).ok()
}

/// The pictures of CSS slot `slot` of the fighter `kind`.
fn read(vol: &Fat32Volume, stock: Option<&Brres>, kind: u32, slot: u32) -> Pictures {
    let Some(f) = by_kind(kind) else { return Pictures::default() };
    let open = |path: String| vol.read_file(&path).ok().and_then(|b| parse_brres(&b).ok());
    let char_no = u32::from(f.char_no) * 10 + 1;
    let csp = open(format!("{PPLUS_ROOT}/pf/menu/common/char_bust_tex/MenSelchrFaceB{:02}0.brres", f.char_no))
        .and_then(|b| texture(&b, Some(&format!("MenSelchrFaceB.{:03}", char_no + slot)), Some(&format!("MenSelchrFaceB.{char_no:03}"))));
    let stc = stock.and_then(|b| texture(b, Some(&format!("InfStc.{:04}", f.picture(slot))), Some(&format!("InfStc.{:04}", f.picture(0)))));
    let face = |slot: u32| open(format!("{PPLUS_ROOT}/pf/info/portrite/InfFace{:04}.brres", f.picture(slot))).and_then(|b| texture(&b, None, None));
    let bp = face(slot).or_else(|| face(0));
    [csp, stc, bp].map(|p| p.map(Arc::new))
}

impl StockPictures {
    /// The pictures of these costumes (fighter's gmCharacterKind, CSS slot). Reads the card: not on an async thread.
    pub fn of(&self, card: &Path, costumes: &[(u32, u32)]) -> HashMap<(u32, u32), Pictures> {
        let stamp = ppo_common::fs_stat::metadata(card).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.card != card || kept.stamp != stamp {
            *kept = Kept { card: card.to_owned(), stamp, pictures: HashMap::new() };
        }
        if costumes.iter().any(|c| !kept.pictures.contains_key(c)) {
            if let Ok(vol) = Fat32Volume::open(card) {
                let stock = vol.read_file(&format!("{PPLUS_ROOT}/pf/menu/common/StockFaceTex.brres")).ok().and_then(|b| parse_brres(&b).ok());
                for &c in costumes {
                    kept.pictures.entry(c).or_insert_with(|| read(&vol, stock.as_ref(), c.0, c.1));
                }
            }
        }
        costumes.iter().filter_map(|c| Some((*c, kept.pictures.get(c)?.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brres_edit::{new_brres, NewTexture};
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};

    fn plain(w: u32, h: u32, c: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: c.repeat((w * h) as usize) }
    }

    #[test]
    fn a_costumes_pictures_are_its_own_or_the_fighters_first() {
        let dir = temp_dir("stock-pictures");
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        let tex = |name: &str, img: Image, w, h| NewTexture { name: name.into(), source: img.pixels(w, h) };
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        // Mario: CharNo 0, cosmetic 0.
        vol.write_file("/Project+/pf/menu/common/char_bust_tex/MenSelchrFaceB000.brres", &new_brres(&[tex("MenSelchrFaceB.001", plain(128, 160, red), 128, 160), tex("MenSelchrFaceB.002", plain(128, 160, blue), 128, 160)]).unwrap()).unwrap();
        vol.write_file("/Project+/pf/menu/common/StockFaceTex.brres", &new_brres(&[tex("InfStc.0001", plain(32, 32, red), 32, 32)]).unwrap()).unwrap();
        // Fox: CharNo 6, cosmetic 7, which is Pikachu's CharNo.
        for (n, c) in [(301, red), (351, blue)] {
            vol.write_file(&format!("/Project+/pf/info/portrite/InfFace{n:04}.brres"), &new_brres(&[tex("InfFace.001", plain(48, 56, c), 48, 56)]).unwrap()).unwrap();
        }
        vol.close().unwrap();
        let stock = StockPictures::default();
        let fox = stock.of(&card, &[(7, 0)])[&(7, 0)][2].clone().unwrap();
        assert_eq!(crate::import::decode_png(&fox).unwrap().rgba[..4], red);
        let got = stock.of(&card, &[(0, 1)]);
        let [csp, stc, bp] = &got[&(0, 1)];
        let csp = crate::import::decode_png(csp.as_ref().unwrap()).unwrap();
        assert_eq!((csp.width, csp.height, &csp.rgba[..4]), (128, 160, &blue[..]));
        let stc = crate::import::decode_png(stc.as_ref().unwrap()).unwrap();
        assert_eq!((stc.width, &stc.rgba[..4]), (32, &red[..]));
        assert!(bp.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
