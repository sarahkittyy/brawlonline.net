//! Mods looked at before they are installed (docs/design/skins-library.md §4.1): each is downloaded and
//! goes through everything an install does, into a small library of its own,
//! `<userData>/skins/looked/<source>-<file>/`. The page shows what is in it, with the checks' verdicts
//! and the pictures, and installing takes the skins from there. The oldest go once they pass
//! [`MAX_BYTES`].

use crate::import::Found;
use crate::library::{ImportResult, Library, OnCostume, SkinSource};
use crate::pack::DiscRead;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What was found. Named anew when an import takes more from a mod than before, so that a mod looked at earlier is
/// downloaded again: 2 since the voices (voices.rs).
const RESULT: &str = "result-2.json";

/// All of them together.
pub const MAX_BYTES: u64 = 128 << 20;

pub fn looked_dir(user_data: &Path) -> PathBuf {
    user_data.join("skins").join("looked")
}

/// `key`'s own library folder (as a `<userData>`).
pub fn dir_of(user_data: &Path, key: &str) -> PathBuf {
    let plain: String = key.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(100).collect();
    looked_dir(user_data).join(plain)
}

/// What was found in the mod before, its skins checked again when the rules or the card changed.
pub fn kept(user_data: &Path, key: &str, card: &Path, disc: Option<DiscRead>) -> Option<(Library, ImportResult)> {
    let dir = dir_of(user_data, key);
    let file = dir.join(RESULT);
    let mut result: ImportResult = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    let mut lib = Library::open(&dir).with_disc(disc);
    if lib.recheck(Some(card)).is_err() || result.added.iter().any(|s| lib.get(&s.sha256).is_none()) {
        return None;
    }
    result.added = lib.all().to_vec();
    if let Ok(f) = std::fs::File::options().write(true).open(&file) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some((lib, result))
}

/// Checks what was found in the mod `key` and keeps it.
#[allow(clippy::too_many_arguments)]
pub fn look(
    user_data: &Path,
    key: &str,
    found: Vec<Found>,
    card: &Path,
    disc: Option<DiscRead>,
    source: SkinSource,
    name: &str,
    author: Option<&str>,
    on_costume: Option<OnCostume>,
) -> Result<(Library, ImportResult), String> {
    let dir = dir_of(user_data, key);
    let _ = std::fs::remove_dir_all(&dir);
    let mut lib = Library::open(&dir).with_disc(disc).telling(on_costume);
    let mut result = lib.add(found, Some(card), source, name)?;
    if let Some(author) = author {
        lib.set_author(&result.added.iter().map(|s| s.sha256.clone()).collect::<Vec<_>>(), author)?;
        result.added = lib.all().to_vec();
    }
    ppo_common::fs_stat::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(RESULT), serde_json::to_vec(&result).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    trim(user_data, MAX_BYTES, &dir);
    Ok((lib, result))
}

/// Takes the ones looked at longest ago out until the rest fit; `keep` stays.
fn trim(user_data: &Path, max: u64, keep: &Path) {
    let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(looked_dir(user_data))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let at = ppo_common::fs_stat::metadata(e.path().join(RESULT)).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            (at, crate::texture_packs::measure(&e.path()).1, e.path())
        })
        .collect();
    all.sort();
    let mut total: u64 = all.iter().map(|a| a.1).sum();
    for (_, size, path) in all {
        if total <= max {
            break;
        }
        if path != keep && std::fs::remove_dir_all(&path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use crate::online::testing::temp_dir;
    use crate::stock::tests::skin_file;

    fn found(variant: &str, fill: u8) -> Found {
        Found { fighter: &FIGHTERS[0], variant: variant.into(), path: format!("FitMario{variant}.pac"), pac: skin_file(0, fill), csp: None, stc: None, bp: None, voice: None }
    }

    #[test]
    fn a_mod_is_looked_at_once_and_installed_from_there() {
        let dir = temp_dir("looked");
        let card = dir.join("no-card.raw");
        assert!(kept(&dir, "gamebanana:5", &card, None).is_none());
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let t = told.clone();
        let on_costume: OnCostume = std::sync::Arc::new(move |done, of| t.lock().unwrap().push((done, of)));
        let mario = vec![found("Gold", 1), found("Blue", 2)];
        let (_, result) = look(&dir, "gamebanana:5", mario, &card, None, SkinSource::File, "Mario pack", Some("someone"), Some(on_costume)).unwrap();
        let mut told = told.lock().unwrap().clone();
        told.sort_unstable();
        assert_eq!(told, [(1, 2), (2, 2)]);
        assert_eq!(result.added.len(), 2);
        // The library itself has none of it yet.
        let mut library = Library::open(&dir);
        assert!(library.all().is_empty());
        let (from, again) = kept(&dir, "gamebanana:5", &card, None).unwrap();
        assert_eq!(again.added, result.added);
        // One of the two.
        let one = again.added[1].sha256.clone();
        let added = library.take(&from, Some(std::slice::from_ref(&one))).unwrap();
        assert_eq!((added.len(), added[0].author.as_deref()), (1, Some("someone")));
        assert_eq!(std::fs::read(library.pac_path(&one)).unwrap(), std::fs::read(from.pac_path(&one)).unwrap());
        assert_eq!(library.take(&from, None).unwrap().len(), 2);
        assert_eq!(Library::open(&dir).all().len(), 2);
        // One looked at before voices were taken is looked at again.
        let dir_5 = dir_of(&dir, "gamebanana:5");
        std::fs::rename(dir_5.join(RESULT), dir_5.join("result.json")).unwrap();
        assert!(kept(&dir, "gamebanana:5", &card, None).is_none());
        std::fs::rename(dir_5.join("result.json"), dir_5.join(RESULT)).unwrap();
        // The oldest goes first.
        look(&dir, "gamebanana:6", vec![found("Red", 3)], &card, None, SkinSource::File, "Red", None, None).unwrap();
        trim(&dir, 0, &dir_of(&dir, "gamebanana:6"));
        assert!(kept(&dir, "gamebanana:5", &card, None).is_none());
        assert!(kept(&dir, "gamebanana:6", &card, None).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
