//! The stages of a profile (ppo-profiles, docs/design/skin-profiles.md): the choices read and set, and stages of a
//! shared profile added to the library without being turned on.

use super::*;
use crate::library::choices::StageChoices;

/// A stage of a shared profile that is to be in the library.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub sha256: String,
    /// Its file's path in what it came in ([`StageSkin::file`]).
    pub file: String,
    pub name: String,
}

impl Stages {
    pub fn choices(&self) -> StageChoices {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.library(PPLUS).choices()
    }

    /// Exactly `choices`; `too`: on top of what is on.
    pub fn choose(&self, choices: &StageChoices, too: bool) -> Result<(), String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library(PPLUS);
        if too { lib.set_choices_too(choices) } else { lib.set_choices(choices) }
        lib.save()
    }

    /// Every stage of the player's.
    pub fn all(&self) -> Vec<StageSkin> {
        self.library(PPLUS).all().to_vec()
    }

    /// The library to read files of ([`Library::path`], [`Library::art_path`]).
    pub fn read(&self) -> Library {
        self.library(PPLUS)
    }

    pub fn prune_own_art<'a>(&self, others: impl Iterator<Item = &'a StageChoices>) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.library(PPLUS).prune_own_art(others);
    }

    /// The first of `builds` that is installed, else any: whose stages a shared one is checked by.
    fn checked_by(&self, builds: &[String]) -> Option<String> {
        let there: Vec<String> = (self.deps.builds)().into_iter().filter(|b| ppo_common::fs_stat::is_file(&b.card)).map(|b| b.id).collect();
        builds.iter().find(|b| there.contains(b)).or(there.first()).cloned()
    }

    /// Adds the stages `wanted` that are in the file `bytes`, and answers for each the sha256 it is kept under. They are on
    /// nowhere yet. `builds`: those they are for.
    pub fn add_shared(&self, builds: &[String], file: &str, bytes: &[u8], from: &From, wanted: &[Wanted]) -> Result<BTreeMap<String, String>, String> {
        let build = self.checked_by(builds).ok_or("This game is not installed.")?;
        let stock = self.stock(&build)?;
        let no = free_id();
        let dir = self.looked(&format!("shared-{no}"));
        let made = (|| {
            let mut lib = Library::open(&dir, &build);
            let Added { added, refused } = lib.add(&stock, stages_in(file, bytes)?, from, &|_, _| {})?;
            let mut out = BTreeMap::new();
            for w in wanted {
                // (An updated mod has other files under the same names.)
                let is = |s: &&StageSkin| s.sha256 == w.sha256;
                let same_file = || added.iter().find(|s| s.file == w.file).or(added.first().filter(|_| added.len() == 1 && wanted.len() == 1));
                if let Some(s) = added.iter().find(is).or_else(same_file) {
                    out.insert(w.sha256.clone(), s.sha256.clone());
                }
            }
            if out.is_empty() {
                let large = !refused.is_empty() && refused.iter().all(|s| s.checks.findings.contains(&Finding::TooLarge));
                return Err(if large { "This stage is too large for the game." } else { "This stage doesn't fit any stage of the game." }.into());
            }
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            let mut own = self.library(&build);
            own.recheck(&stock)?;
            let had: Vec<String> = own.all().iter().map(|s| s.sha256.clone()).collect();
            let shas: Vec<String> = out.values().cloned().collect();
            own.take(&lib, Some(&shas))?;
            for w in wanted {
                if let Some(sha) = out.get(&w.sha256).filter(|sha| !had.contains(sha)) {
                    own.rename(sha, &w.name);
                }
            }
            own.save()?;
            Ok(out)
        })();
        let _ = std::fs::remove_dir_all(&dir);
        made
    }

    /// Keeps `pictures` (the icon and the wide one, PNGs) for the stage or layout `of` of `build` as some of the player's own;
    /// answers what chooses them. The choice itself stays as it was.
    pub fn add_shared_art(&self, build: &str, of: &str, pictures: [Vec<u8>; 2]) -> Result<crate::art::Chosen, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.library(build).keep_own_art(of, pictures)
    }

    pub fn remove_all(&self, shas: &[String]) -> Result<(), String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library(PPLUS);
        shas.iter().try_for_each(|sha| lib.remove(sha))
    }

    /// [`Stages::card_files`] with other choices than those now.
    pub fn card_files_of(&self, build: &BuildCard, for_: For, choices: &StageChoices) -> Result<Vec<VirtualFile>, String> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let mut lib = self.library(&build.id);
        lib.set_choices(choices);
        if lib.on().is_empty() {
            return Ok(Vec::new());
        }
        lib.card_files(&build.card, &layouts::root_of(&build.card, &build.folder)?, for_)
    }
}

/// A number no other import has now.
fn free_id() -> u128 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}
