//! A skin's pictures in a match (docs/design/skins-library.md §8): one small BRRES per skin, kept in
//! `<userData>/skins/pictures/<costume sha256>.brres` and named in `Online/skins.json`; Dolphin
//! copies it into the game's memory for a port that plays the skin (GameBridge
//! SyncSkinPictures), and the game plugin (skins.cpp) shows it instead of the stock battle
//! portrait and stock icons. Textures by role, not by the game's names (the plugin knows the
//! port, so the base slot never matters here):
//!
//! - `bp` battle portrait, 96x112 (P+'s own are 48x56);
//! - `stc` stock icon, 32x32;
//! - `csp` CSS portrait, 128x160 (carried for the CSS; the plugin does not show it yet).
//!
//! Each is 8-bit indexed with an RGB5A3 palette, as P+'s own pictures are. A file is at most
//! [`PICTURES_SIZE`] (the plugin's buffer for a port).

use crate::brres_edit::{new_brres, NewTexture};
use crate::extra_slots::Image;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The most a pictures file may hold (the plugin's buffer for a port).
pub const PICTURES_SIZE: u32 = 0x10000;

pub const BP_SIZE: (u32, u32) = (96, 112);
pub const STC_SIZE: (u32, u32) = (32, 32);
pub const CSP_SIZE: (u32, u32) = (128, 160);

/// Where the pictures files are kept, `<userData>/skins/pictures/<costume sha256>.brres`, made when
/// Play starts.
pub fn pictures_dir(user_data: &Path) -> PathBuf {
    user_data.join("skins").join("pictures")
}

/// The pictures file of the skin whose costume is `sha256`.
pub fn host_path(dir: &Path, sha256: &str) -> PathBuf {
    dir.join(format!("{sha256}.brres"))
}

/// It is made, and of the skin's pictures as they are (`since`: when they last changed, milliseconds since 1970).
pub fn has(dir: &Path, sha256: &str, since: Option<u64>) -> bool {
    let made = ppo_common::fs_stat::metadata(host_path(dir, sha256)).ok().and_then(|m| m.modified().ok());
    let made = made.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    made.is_some_and(|t| t.as_millis() as u64 >= since.unwrap_or(0))
}

/// Deletes a skin's file; as [`prune`], only while no game runs.
pub fn remove(dir: &Path, sha256: &str) {
    let _ = std::fs::remove_file(host_path(dir, sha256));
}

/// Writes a pictures file (beside, then renamed: the game never reads half of one).
pub fn write(dir: &Path, sha256: &str, file: &[u8]) -> std::io::Result<()> {
    ppo_common::fs_stat::create_dir_all(dir)?;
    let tmp = dir.join(format!("{sha256}.tmp"));
    std::fs::write(&tmp, file)?;
    std::fs::rename(&tmp, host_path(dir, sha256))
}

/// Deletes the pictures files of skins not in the library (`keep`); only while no game runs (Play's
/// start).
pub fn prune(dir: &Path, keep: &HashSet<String>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for f in read.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let stray = match name.strip_suffix(".brres") {
            Some(key) => !keep.contains(key),
            None => name.ends_with(".tmp"),
        };
        if stray {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// The pictures file of a skin with these pictures; None when it has none.
pub fn pictures_file(csp: Option<&Image>, stc: Option<&Image>, bp: Option<&Image>) -> Result<Option<Vec<u8>>, String> {
    file_of([("bp", bp, BP_SIZE), ("stc", stc, STC_SIZE), ("csp", csp, CSP_SIZE)], PICTURES_SIZE)
}

/// The same for a real Wii, whose plugin reads it off the card into less memory (skins.cpp): the battle portrait as
/// large as Project+'s own, and no CSS portrait.
pub fn console_file(stc: Option<&Image>, bp: Option<&Image>) -> Result<Option<Vec<u8>>, String> {
    file_of([("bp", bp, (48, 56)), ("stc", stc, STC_SIZE)], CONSOLE_SIZE)
}

/// The most [`console_file`] may hold.
pub const CONSOLE_SIZE: u32 = 0x1800;

fn file_of<const N: usize>(pictures: [(&str, Option<&Image>, (u32, u32)); N], most: u32) -> Result<Option<Vec<u8>>, String> {
    let mut textures = Vec::new();
    for (name, img, (w, h)) in pictures {
        if let Some(img) = img.filter(|i| i.width > 0 && i.height > 0) {
            textures.push(NewTexture { name: name.to_owned(), source: img.pixels(w, h) });
        }
    }
    if textures.is_empty() {
        return Ok(None);
    }
    let file = new_brres(&textures)?;
    if file.len() > most as usize {
        return Err(format!("The pictures file is {} bytes, over {most}", file.len()));
    }
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_brawl_assets::formats::brres::{parse_brres, parse_tex0};

    fn image(w: u32, h: u32) -> Image {
        let rgba = (0..w * h).flat_map(|i| [(i % 251) as u8, (i % 7) as u8 * 30, 200, if i % 5 == 0 { 0 } else { 255 }]).collect();
        Image { width: w, height: h, rgba }
    }

    #[test]
    fn one_brres_of_the_roles_within_the_plugins_buffer() {
        let file = pictures_file(Some(&image(300, 400)), Some(&image(64, 64)), Some(&image(48, 56))).unwrap().unwrap();
        assert!(file.len() <= PICTURES_SIZE as usize, "{} bytes", file.len());
        assert_eq!(&file[..4], b"bres");
        let b = parse_brres(&file).unwrap();
        let mut tex: Vec<(String, u16, u16)> = b
            .files
            .iter()
            .filter(|f| f.tag == "TEX0")
            .map(|f| {
                let t = parse_tex0(&f.data, &f.name).unwrap();
                (f.name.clone(), t.width as u16, t.height as u16)
            })
            .collect();
        tex.sort();
        assert_eq!(tex, vec![("bp".into(), 96, 112), ("csp".into(), 128, 160), ("stc".into(), 32, 32)]);
        assert_eq!(b.files.iter().filter(|f| f.tag == "PLT0").count(), 3, "C8 with a palette each");
        // Only some pictures, or none.
        let only = pictures_file(None, Some(&image(32, 32)), None).unwrap().unwrap();
        assert_eq!(parse_brres(&only).unwrap().files.iter().filter(|f| f.tag == "TEX0").count(), 1);
        assert!(pictures_file(None, None, None).unwrap().is_none());
        // A Wii's has room for both (console_file fails past it).
        let wii = console_file(Some(&image(64, 64)), Some(&image(96, 112))).unwrap().unwrap();
        assert_eq!(parse_brres(&wii).unwrap().files.iter().filter(|f| f.tag == "TEX0").count(), 2);
    }

    #[test]
    fn kept_by_costume_and_pruned() {
        let dir = crate::online::testing::temp_dir("pictures");
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        write(&dir, &a, b"bres1").unwrap();
        write(&dir, &b, b"bres2").unwrap();
        assert!(has(&dir, &a, None) && has(&dir, &b, Some(1)));
        assert!(!has(&dir, &a, Some(u64::MAX)), "of the pictures it had before");
        prune(&dir, &[a.clone()].into_iter().collect());
        assert!(has(&dir, &a, None) && !has(&dir, &b, None));
        remove(&dir, &a);
        assert!(!has(&dir, &a, None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
