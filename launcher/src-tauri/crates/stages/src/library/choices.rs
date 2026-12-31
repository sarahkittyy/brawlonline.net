//! What a profile (ppo-profiles, docs/design/skin-profiles.md) keeps of the stages: which are on where, in every build,
//! and the pictures of the stage select. The stages themselves are in the library, once, whichever profiles have them on.

use super::*;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageChoices {
    /// By the build: which layout shows which stage (by its sha256).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub on: BTreeMap<String, BTreeMap<String, String>>,
    /// By the stage, or `<build>.<layout>`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub art: BTreeMap<String, Chosen>,
}

impl StageChoices {
    /// The stages that are on somewhere.
    pub fn stages(&self) -> BTreeSet<&str> {
        self.on.values().flat_map(|on| on.values()).map(String::as_str).collect()
    }
}

impl Library {
    pub fn choices(&self) -> StageChoices {
        let on = self.everywhere().into_iter().map(|(b, on)| (b.to_owned(), on.clone())).collect();
        StageChoices { on, art: self.art.clone() }
    }

    /// Exactly `choices`, not saved: everything else is off. (Stages no longer here, or that don't fit there, are left
    /// out; one that isn't checked for a build yet is when it is, [`Library::recheck`].)
    pub fn set_choices(&mut self, choices: &StageChoices) {
        self.on.clear();
        self.others.values_mut().for_each(|b| b.on.clear());
        self.art = choices.art.iter().filter(|(of, _)| self.has_art_of(of)).map(|(of, c)| (of.clone(), c.clone())).collect();
        self.add_on(choices);
    }

    /// `choices` on top of what is on, not saved: a stage's place goes to theirs.
    pub fn set_choices_too(&mut self, choices: &StageChoices) {
        let art: Vec<_> = choices.art.iter().filter(|(of, _)| self.has_art_of(of)).map(|(of, c)| (of.clone(), c.clone())).collect();
        self.art.extend(art);
        self.add_on(choices);
    }

    /// (A layout's has a dot, a stage's is its sha256.)
    fn has_art_of(&self, of: &str) -> bool {
        of.contains('.') || self.get(of).is_some()
    }

    fn add_on(&mut self, choices: &StageChoices) {
        for (build, on) in &choices.on {
            let own = *build == self.build;
            let fits = |layout: &str, sha: &str| {
                let Some(skin) = self.get(sha) else { return false };
                if own {
                    return self.unchecked.contains(sha) || skin.checks.on(layout);
                }
                self.others.get(build).and_then(|b| b.checks.get(sha)).is_none_or(|c| c.on(layout))
            };
            let on: Vec<(String, String)> = on.iter().filter(|(l, sha)| fits(l, sha)).map(|(l, sha)| (l.clone(), sha.clone())).collect();
            if own {
                self.on.extend(on);
            } else if !on.is_empty() {
                self.others.entry(build.clone()).or_default().on.extend(on);
            }
        }
    }

    /// Drops the pictures the player gave that neither they nor any of `others` have chosen.
    pub fn prune_own_art<'a>(&self, others: impl Iterator<Item = &'a StageChoices>) {
        let used: BTreeSet<&str> = others.flat_map(|c| c.art.values()).chain(self.art.values()).filter_map(|c| c.own.as_deref()).collect();
        for f in std::fs::read_dir(self.dir.join("art")).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            let own = name.rsplit_once("-own-").and_then(|(_, rest)| rest.split('-').next());
            if own.is_some_and(|own| !used.contains(own)) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}
