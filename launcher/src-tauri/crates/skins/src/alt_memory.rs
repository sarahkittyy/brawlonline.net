//! A hidden costume of a mod's card that does not fit in the fighter's memory.
//!
//! P+Ex's "Hidden Alt Costume Sets" (Cobalt X) plays `Fit<Name>AltZ.pac` / `AltR.pac` for a slot locked in with Z or R
//! held. The game keeps the costume, unpacked, and its built model in the fighter's resource heap, beside the
//! fighter's animations (docs/design/skins-library.md §11.1). With too little left the model is not built and the game
//! crashes as the fighter appears: Cobalt X 1.35.2's Lyn in AltZ, 19,600 bytes too large (bug report #1295). Our copy of
//! such a card has the costume with as few of its textures at half their size as make it fit. Its model stays as it is,
//! so what a match computes does too.

use std::collections::BTreeMap;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;
use skin_check::{check_unpacked, unpacked_size};

use crate::brres_edit::{halves, with_halved};
use crate::costume_check::unpack;
use crate::pack::packed_costume;

/// A fighter's resource heap (`Fighter{N}Resoruce`), and what the animations' block in it takes besides the file.
const HEAP: usize = 0x553400;
const BLOCK: usize = 0x40;
/// Left free of it once a costume is made smaller (skin_check's margin).
const SPARE: usize = 16 * 1024;
/// More than a built model takes: a costume that fits with this much more is not read whole.
const LARGEST_MODEL: usize = 512 * 1024;

/// What a costume takes of the heap. None for one that can't be read.
fn need(pac: &[u8]) -> Option<usize> {
    Some(check_unpacked(&unpack(pac).ok()?).ok()?.memory())
}

/// The costume within `room` bytes, and the names of the textures halved for it. None when halving is not enough.
pub fn made_to_fit(pac: &[u8], room: usize) -> Option<(Vec<u8>, Vec<String>)> {
    let mut arc = unpack(pac).ok()?;
    let mut over = check_unpacked(&arc).ok()?.memory().checked_sub(room).filter(|&n| n > 0)?;
    let mut names = Vec::new();
    while over > 0 {
        // Each texture once more: the one that saves just enough, else the one that saves most (of two that save the
        // same, one not halved yet).
        let all = texture_entries(&arc).into_iter().flat_map(|(at, size)| {
            halves(&arc[at..at + size]).into_iter().map(move |(name, sizes)| (sizes[0] - sizes[1], at, size, name))
        });
        let mut all: Vec<_> = all.filter(|t| t.0 > 0).collect();
        all.sort_by_cached_key(|t| (t.0, names.contains(&t.3), t.1, t.3.clone()));
        let (saves, at, size, name) = all.iter().find(|t| t.0 >= over).or_else(|| all.iter().find(|t| t.0 == all[all.len() - 1].0))?.clone();
        let smaller = with_halved(&arc[at..at + size], &BTreeMap::from([(name.clone(), 1)]))?;
        let mut out = arc[..at].to_vec();
        out[at - 0x1C..at - 0x18].copy_from_slice(&u32::try_from(smaller.len()).ok()?.to_be_bytes());
        out.extend_from_slice(&smaller);
        out.resize(out.len().next_multiple_of(0x20), 0);
        out.extend_from_slice(arc.get((at + size).next_multiple_of(0x20)..).unwrap_or_default());
        arc = out;
        over = over.saturating_sub(saves);
        names.push(name);
    }
    // (A BRRES is padded: what was counted can be some bytes off.)
    (check_unpacked(&arc).ok()?.memory() <= room + SPARE / 2).then(|| (packed_costume(&arc), names))
}

/// Where an archive's BRRES entries are, and their sizes.
fn texture_entries(arc: &[u8]) -> Vec<(usize, usize)> {
    let number = |at: usize| arc.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let count = arc.get(6..8).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
    let (mut out, mut at) = (Vec::new(), 0x40);
    for _ in 0..count {
        let Some(size) = number(at + 4) else { break };
        let data = at + 0x20;
        if arc.get(data..data + size).is_some_and(|d| d.starts_with(b"bres")) {
            out.push((data, size));
        }
        at = (data + size).next_multiple_of(0x20);
    }
    out
}

/// The hidden costumes our copy of a mod's card needs smaller, by their paths on it. Nothing on a card that needs none;
/// a card it cannot read gets nothing.
pub fn alt_memory_fix(image: &str, folder: &str, log: &dyn Fn(&str)) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let result = FatImage::open(image).and_then(|mut fat| {
        let result = fix_in(&mut fat, folder, &mut out, log);
        let _ = fat.close();
        result
    });
    if let Err(err) = result {
        log(&format!("Could not check the size of {folder}'s alt costumes on {image}: {}", err.message));
    }
    out
}

fn fix_in(fat: &mut FatImage, folder: &str, out: &mut Vec<(String, Vec<u8>)>, log: &dyn Fn(&str)) -> Result<(), Error> {
    let root = format!("/{folder}/pf/fighter");
    if !fat.exists(&root)? {
        return Ok(());
    }
    for dir in fat.readdir(&root)?.into_iter().filter(|e| e.is_directory && !e.name.starts_with('.')) {
        let files: Vec<_> = fat.readdir(&format!("{root}/{}", dir.name))?.into_iter().filter(|e| !e.is_directory).collect();
        let size_of = |name: &str| files.iter().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.size as usize);
        for alt in &files {
            let lower = alt.name.to_ascii_lowercase();
            let Some(fit) = lower.strip_suffix("altz.pac").or(lower.strip_suffix("altr.pac")).filter(|f| f.starts_with("fit")) else { continue };
            // (Fighters with their animations in other files have them laid out otherwise.)
            let Some(room) = size_of(&format!("{fit}motionetc.pac")).and_then(|motion| HEAP.checked_sub(motion + BLOCK)) else { continue };
            let path = format!("{root}/{}/{}", dir.name, alt.name);
            let unpacked = unpacked_size(&fat.read_file_head(&path, 8)?).unwrap_or(alt.size as usize);
            if unpacked + LARGEST_MODEL <= room {
                continue;
            }
            let pac = fat.read_file(&path)?;
            let Some(takes) = need(&pac).filter(|&n| n > room) else { continue };
            // The room is worked out, and some fighters have more: a numbered costume as large shows that it fits.
            let mut fits = false;
            for other in &files {
                let name = other.name.to_ascii_lowercase();
                let number = name.strip_prefix(fit).and_then(|n| n.strip_suffix(".pac"));
                if number.is_none_or(|n| n.len() != 2 || !n.bytes().all(|b| b.is_ascii_digit())) {
                    continue;
                }
                let path = format!("{root}/{}/{}", dir.name, other.name);
                if unpacked_size(&fat.read_file_head(&path, 8)?).unwrap_or(other.size as usize) + LARGEST_MODEL < takes {
                    continue;
                }
                if need(&fat.read_file(&path)?).is_some_and(|n| n >= takes) {
                    fits = true;
                    break;
                }
            }
            if fits {
                continue;
            }
            match made_to_fit(&pac, room.saturating_sub(SPARE)) {
                Some((data, names)) => {
                    log(&format!("{folder}'s {} takes {takes} bytes of {room}, which crashes the game: the copy has {} at half size", alt.name, names.join(", ")));
                    out.push((path, data));
                }
                None => log(&format!("{folder}'s {} takes {takes} bytes of {room}, and can't be made smaller", alt.name)),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use ppo_brawl_assets::fat32_writer::Fat32Volume;
    use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use skin_check::fixtures::{arc, bones, brres};

    use super::*;

    /// A costume with textures of 256x256, 128x128 and 64x64 bytes.
    fn costume() -> Vec<u8> {
        let tex = |side: u16| build_tex0(1, side.into(), side.into(), &vec![9; usize::from(side).pow(2)]);
        let textures = build_brres(&[("Body", tex(256)), ("Face", tex(128)), ("Iris", tex(64))], &[]);
        arc(&[(2, brres(&bones(5), 9, 1)), (3, textures), (4, Vec::new())])
    }

    fn halved(pac: &[u8], over: usize) -> Option<Vec<String>> {
        let room = need(pac).unwrap() - over;
        let (data, names) = made_to_fit(pac, room)?;
        assert!(need(&data).unwrap() <= room + 0x40, "{over}");
        let models = |p: &[u8]| check_unpacked(&unpack(p).unwrap()).unwrap().models;
        assert_eq!(models(&data), models(pac));
        Some(names)
    }

    #[test]
    fn halves_the_texture_that_saves_just_enough() {
        let pac = costume();
        assert_eq!(halved(&pac, 1_000).unwrap(), ["Iris"]);
        assert_eq!(halved(&packed_costume(&pac), 10_000).unwrap(), ["Face"]);
        assert_eq!(halved(&pac, 40_000).unwrap(), ["Body"]);
        assert_eq!(halved(&pac, 55_000).unwrap(), ["Body", "Face"]);
        // What fits, and what no halving makes fit.
        assert!(made_to_fit(&pac, need(&pac).unwrap()).is_none());
        assert!(halved(&pac, 86_000).is_none());
    }

    #[test]
    fn only_a_hidden_costume_larger_than_the_room_and_every_numbered_one() {
        let image = std::env::temp_dir().join(format!("alt-memory-{}.raw", std::process::id()));
        let pac = costume();
        let motion = |room: usize| vec![0; HEAP - BLOCK - room];
        let (fits, over) = (need(&pac).unwrap(), need(&pac).unwrap() - 1_000);
        let fixed = |files: &[(&str, Vec<u8>)]| {
            let image = image.to_str().unwrap();
            make_empty_fat32_image(image, EmptyFat32::default()).unwrap();
            let mut vol = Fat32Volume::open_with(image, true).unwrap();
            files.iter().for_each(|(p, d)| vol.write_file(&format!("/Cobalt/pf/fighter/lyn/{p}"), d).unwrap());
            vol.close().unwrap();
            let logs = RefCell::new(Vec::new());
            let out = alt_memory_fix(image, "Cobalt", &|m| logs.borrow_mut().push(m.to_owned()));
            (out.into_iter().map(|f| f.0).collect::<Vec<_>>(), logs.into_inner())
        };
        let (paths, logs) = fixed(&[("FitLYNMotionEtc.pac", motion(over)), ("FitLYNAltZ.pac", packed_costume(&pac)), ("FitLYN00.pac", b"?".to_vec())]);
        assert_eq!(paths, ["/Cobalt/pf/fighter/lyn/FitLYNAltZ.pac"]);
        assert_eq!(logs, [format!("Cobalt's FitLYNAltZ.pac takes {fits} bytes of {over}, which crashes the game: the copy has Body at half size")]);
        let nothing = (vec![], vec![]);
        assert_eq!(fixed(&[("FitLYNMotionEtc.pac", motion(fits)), ("FitLYNAltZ.pac", pac.clone())]), nothing);
        assert_eq!(fixed(&[("FitLYNMotionEtc.pac", motion(over)), ("FitLYNAltR.pac", pac.clone()), ("fitlyn03.pac", pac.clone())]), nothing);
        assert_eq!(fixed(&[("FitLYNAltZ.pac", pac)]), nothing);
        let _ = std::fs::remove_file(&image);
    }
}
