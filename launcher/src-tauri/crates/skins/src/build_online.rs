//! Whether the player's skins may show online in another Brawl build than Project+ (replace.rs): that is up to
//! the costume of the build a skin takes the place of, or would if it were turned on.

use crate::card_list::BuildCard;
use crate::fighters::{by_cosmetic, missing_from};
use crate::library::{Library, LibrarySkin};
use crate::library_setup::build_costumes;
use crate::pack::DiscRead;
use crate::replace::{default_slot, named_number, ReplaceSlot};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

/// What a build's costumes were read from: they are the same while this is.
#[derive(Clone, PartialEq)]
struct Read {
    card: PathBuf,
    folder: String,
    size: u64,
    changed: Option<SystemTime>,
    disc: bool,
}

/// The costumes each skin (by sha256) may replace, by build.
type Known = BTreeMap<String, (Read, BTreeMap<String, Vec<ReplaceSlot>>)>;

/// Kept while the launcher runs: a fighter's costumes take a while to read and unpack.
static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());

fn read_of(build: &BuildCard, disc: bool) -> Result<Read, String> {
    let meta = std::fs::metadata(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    Ok(Read { card: build.card.clone(), folder: build.folder.clone(), size: meta.len(), changed: meta.modified().ok(), disc })
}

/// Whether each skin of the library may show online in `build`, by sha256. Those that can't be used there are left out.
pub fn online_in(library: &Library, build: &BuildCard, disc: Option<&DiscRead>) -> Result<BTreeMap<String, bool>, String> {
    let read = read_of(build, disc.is_some())?;
    // (Held throughout: a second ask waits for the first one's answers.)
    let mut known = KNOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (was, slots) = known.entry(build.id.clone()).or_insert_with(|| (read.clone(), BTreeMap::new()));
    if *was != read {
        *was = read;
        slots.clear();
    }
    let usable = |s: &&LibrarySkin| s.checks.usable() && by_cosmetic(s.fighter).is_some_and(|f| !missing_from(&build.id).contains(&f.kind));
    let skins: Vec<&LibrarySkin> = library.all().iter().filter(usable).collect();
    let mut new: BTreeMap<u32, Vec<&LibrarySkin>> = BTreeMap::new();
    for skin in skins.iter().filter(|s| !slots.contains_key(&s.sha256)) {
        new.entry(skin.fighter).or_default().push(skin);
    }
    if !new.is_empty() {
        let vol = Fat32Volume::open(&build.card).map_err(|e| format!("Could not read the SD card: {e}"))?;
        for (fighter, skins) in new {
            let Some(fighter) = by_cosmetic(fighter) else { continue };
            let costumes = build_costumes(&vol, build, fighter, disc)?;
            for skin in skins {
                // (Removed meanwhile: not asked about again.)
                if let Ok(pac) = std::fs::read(library.pac_path(&skin.sha256)) {
                    slots.insert(skin.sha256.clone(), costumes.slots(&pac));
                }
            }
        }
    }
    let online = |s: &&LibrarySkin| {
        let of = slots.get(&s.sha256)?;
        let fighter = by_cosmetic(s.fighter)?;
        let no = s.replaces.get(&build.id).copied().or_else(|| {
            default_slot(of, named_number(s.origin.as_deref(), fighter), &library.replaced(&build.id, s.fighter, &s.sha256))
        })?;
        Some((s.sha256.clone(), of.iter().find(|o| o.no == no)?.online))
    };
    Ok(skins.iter().filter_map(online).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{find_skins, ArchiveFile};
    use crate::library::SkinSource;
    use crate::online::testing::temp_dir;
    use crate::stock::tests::{skin_file, stock_file};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};

    #[test]
    fn a_skin_is_online_by_the_costume_it_has_in_the_build() {
        let dir = temp_dir("build-online");
        let build = |id: &str, costumes: &[u8]| {
            let card = dir.join(format!("{id}.raw"));
            make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
            let mut vol = Fat32Volume::open_with(&card, true).unwrap();
            for no in costumes {
                vol.write_file(&format!("/B/pf/fighter/mario/FitMario{no:02}.pac"), &stock_file(*no)).unwrap();
            }
            vol.close().unwrap();
            BuildCard { id: id.into(), name: id.into(), card, folder: "B".into() }
        };
        let mut lib = Library::open(&dir);
        let found = find_skins(vec![ArchiveFile { path: "FitMario01.pac".into(), data: skin_file(0, 9) }]);
        let sha = lib.add(found, None, SkinSource::File, "Skin").unwrap().added[0].sha256.clone();
        // Off: by the costume it would take. (Costume 1 has another skeleton.)
        let (both, other) = (build("test-both", &[0, 1]), build("test-other", &[1]));
        assert!(online_in(&lib, &both, None).unwrap()[&sha]);
        assert!(!online_in(&lib, &other, None).unwrap()[&sha]);
        // On: by the one it has.
        lib.set_replace(&sha, "test-both", Some(1)).unwrap();
        assert!(!online_in(&lib, &both, None).unwrap()[&sha]);
        lib.set_replace(&sha, "test-both", Some(0)).unwrap();
        assert!(online_in(&lib, &both, None).unwrap()[&sha]);
        // A build without the fighter's costumes; a card that is gone.
        assert!(online_in(&lib, &build("test-none", &[]), None).unwrap().is_empty());
        std::fs::remove_file(&both.card).unwrap();
        assert!(online_in(&lib, &both, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
