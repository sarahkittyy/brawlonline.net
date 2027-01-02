//! Pictures the player gives a skin (docs/design/skins-library.md §5.1), of their own or made of the skin
//! (art_service.rs): its portrait on the character select screen, its stock icon and its battle portrait. They
//! take the place of what its mod had, which is kept beside them and comes back when they are taken off.

use crate::extra_slots::Image;
use crate::import::{decode_png, encode_png};
use crate::library::{now_ms, Library, LibrarySkin};
use crate::portraits;
use crate::thumbnails::decode_jpeg;
use std::path::PathBuf;

/// The kinds of picture, as the page and the files' names have them.
pub const KINDS: [&str; 3] = ["csp", "stc", "bp"];

/// The largest file taken.
const MAX_FILE: usize = 32 * 1024 * 1024;

/// How far off a picture's shape may be and still fill its place.
const SAME_SHAPE: f32 = 0.06;

/// A picture kind's flag in the manifest: the skin has one.
fn has<'a>(skin: &'a mut LibrarySkin, kind: &str) -> Option<&'a mut bool> {
    match kind {
        "csp" => Some(&mut skin.has_csp),
        "stc" => Some(&mut skin.has_stc),
        "bp" => Some(&mut skin.has_bp),
        _ => None,
    }
}

impl Library {
    /// The skin's picture of `kind` and where its mod's is kept.
    fn places(&self, sha256: &str, kind: &str) -> Result<(PathBuf, PathBuf), String> {
        let place = |kind: &str| self.picture_path(sha256, kind).ok_or("No such picture");
        Ok((place(kind)?, place(&format!("{kind}.mod"))?))
    }

    /// Gives a skin the player's picture `img`.
    pub fn set_picture(&mut self, sha256: &str, kind: &str, img: &Image) -> Result<(), String> {
        let mut skin = self.get(sha256).ok_or("No such skin")?.clone();
        let had = *has(&mut skin, kind).ok_or("No such picture")?;
        let (place, mods) = self.places(sha256, kind)?;
        let failed = |e: std::io::Error| format!("Could not save the picture: {e}");
        let png = encode_png(img)?;
        if had && !skin.custom.iter().any(|k| k == kind) {
            std::fs::rename(&place, &mods).map_err(failed)?;
        }
        std::fs::write(&place, png).map_err(failed)?;
        self.change(sha256, |s| {
            for list in [&mut s.custom, &mut s.given] {
                if !list.iter().any(|k| k == kind) {
                    list.push(kind.to_owned());
                }
            }
            has(s, kind).into_iter().for_each(|h| *h = true);
            s.pictures_at = Some(now_ms());
        })
    }

    /// Gives a skin a picture drawn of it, which is drawn again when the skin is made again.
    pub fn set_drawn(&mut self, sha256: &str, kind: &str, img: &Image) -> Result<(), String> {
        self.set_picture(sha256, kind, img)?;
        self.change(sha256, |s| s.given.retain(|k| k != kind))
    }

    /// Takes the player's picture off a skin: it has its mod's again, or none.
    pub fn reset_picture(&mut self, sha256: &str, kind: &str) -> Result<(), String> {
        if !self.get(sha256).ok_or("No such skin")?.custom.iter().any(|k| k == kind) {
            return Ok(());
        }
        let (place, mods) = self.places(sha256, kind)?;
        let _ = std::fs::remove_file(&place);
        let back = std::fs::rename(&mods, &place).is_ok();
        self.change(sha256, |s| {
            s.custom.retain(|k| k != kind);
            s.given.retain(|k| k != kind);
            has(s, kind).into_iter().for_each(|h| *h = back);
            s.pictures_at = Some(now_ms());
        })
    }
}

/// A picture file of the player's (PNG or JPEG) as the picture `kind`: filling it when it has its shape or no
/// see-through parts (its middle), else whole.
pub fn picture_of(file: &[u8], kind: &str) -> Result<Image, String> {
    let (w, h) = portraits::size_of(kind).ok_or("No such picture")?;
    if file.len() > MAX_FILE {
        return Err("The picture is too large.".into());
    }
    let img = if file.starts_with(&[0xFF, 0xD8]) { decode_jpeg(file) } else { decode_png(file) };
    let img = img.map_err(|_| "This is not a PNG or JPEG picture.")?;
    let (iw, ih) = (img.width as f32, img.height as f32);
    let shape = (iw / ih) / (w as f32 / h as f32);
    if (shape - 1.0).abs() <= SAME_SHAPE {
        return Ok(portraits::part_of(&img, (0.0, 0.0, iw, ih), (w, h)));
    }
    let opaque = img.rgba.chunks_exact(4).all(|p| p[3] == 255);
    let (by_width, by_height) = (iw / w as f32, ih / h as f32);
    let scale = if opaque { by_width.min(by_height) } else { by_width.max(by_height) };
    let (fw, fh) = (w as f32 * scale, h as f32 * scale);
    // (A whole portrait stands on the bottom, as the game's do; an icon is in the middle.)
    let y = if !opaque && kind != "stc" { ih - fh } else { (ih - fh) / 2.0 };
    Ok(portraits::part_of(&img, ((iw - fw) / 2.0, y, fw, fh), (w, h)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::testing::temp_dir;

    fn plain(w: u32, h: u32, c: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: c.repeat((w * h) as usize) }
    }

    fn at(img: &Image, x: u32, y: u32) -> &[u8] {
        &img.rgba[((y * img.width + x) * 4) as usize..][..4]
    }

    #[test]
    fn the_players_picture_takes_the_mods_place_until_it_is_taken_off() {
        let dir = temp_dir("art");
        let sha = "a".repeat(64);
        let skins = dir.join("skins");
        ppo_common::fs_stat::create_dir_all(skins.join("library")).unwrap();
        let skin = serde_json::json!({
            "sha256": sha, "size": 1, "build": "pplus", "fighter": 11, "kind": 11, "baseSlot": 0, "enabled": true, "name": "Sans",
            "source": { "kind": "file" }, "addedAt": 1, "checks": { "bones": "same", "unpacked": 1, "fits": true }, "hasCsp": true,
        });
        std::fs::write(skins.join("library.json"), serde_json::json!({ "v": 1, "skins": [skin] }).to_string()).unwrap();
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let mut lib = Library::open(&dir);
        std::fs::write(lib.picture_path(&sha, "csp").unwrap(), encode_png(&plain(4, 4, red)).unwrap()).unwrap();
        let shown = |lib: &Library| lib.pictures(&sha).map(|p| p.map(|p| p.rgba[..4].to_vec()));

        // Twice: what is kept is the mod's, not the player's first.
        for colour in [[0, 255, 0, 255], blue] {
            lib.set_picture(&sha, "csp", &plain(4, 4, colour)).unwrap();
        }
        lib.set_picture(&sha, "stc", &plain(4, 4, blue)).unwrap();
        let mut lib = Library::open(&dir);
        assert_eq!(shown(&lib), [Some(blue.to_vec()), Some(blue.to_vec()), None]);
        assert_eq!(lib.get(&sha).unwrap().custom, ["csp", "stc"]);
        assert!(lib.get(&sha).unwrap().pictures_at.is_some());

        for kind in KINDS {
            lib.reset_picture(&sha, kind).unwrap();
        }
        let s = lib.get(&sha).unwrap();
        assert_eq!((s.has_csp, s.has_stc, s.has_bp, s.custom.len()), (true, false, false, 0));
        assert_eq!(shown(&lib), [Some(red.to_vec()), None, None]);

        assert!(lib.set_picture(&sha, "hat", &plain(4, 4, red)).is_err());
        lib.set_picture(&sha, "csp", &plain(4, 4, blue)).unwrap();
        lib.remove(&sha).unwrap();
        assert_eq!(std::fs::read_dir(lib.files()).unwrap().count(), 0, "the mod's picture went too");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_picture_of_another_shape_is_cut_or_kept_whole() {
        let (red, clear) = ([255, 0, 0, 255], [0, 0, 0, 0]);
        // A photo fills the portrait.
        let wide = picture_of(&encode_png(&plain(400, 100, red)).unwrap(), "csp").unwrap();
        assert_eq!((wide.width, wide.height), portraits::size_of("csp").unwrap());
        assert_eq!((at(&wide, 0, 0), at(&wide, wide.width - 1, wide.height - 1)), (&red[..], &red[..]));
        // A cut-out stands on its bottom, whole.
        let mut cut = plain(400, 100, red);
        cut.rgba[..4].copy_from_slice(&clear);
        let cut = picture_of(&encode_png(&cut).unwrap(), "csp").unwrap();
        assert_eq!((at(&cut, 128, 0), at(&cut, 128, cut.height - 1)), (&clear[..], &red[..]));
        assert!(picture_of(b"no picture", "csp").is_err());
    }
}
